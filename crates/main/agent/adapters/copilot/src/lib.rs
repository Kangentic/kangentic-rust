//! The adapter for Copilot.
//!
//! A module in the folder of the agent is one file of the original. An adapter has the members of the
//! original's `AgentAdapter` as constants and methods of its own. The task that owns that interface joins them.
//!
//! What the original keeps in a variable of a file, such as a config it has read, is a field of the adapter. The
//! app makes one of each adapter and shares it.
//!
//! A function that reads the disk blocks, as in `kangentic-agent-launch`. Async code runs it on tokio's threads
//! for blocking work, and the async functions here do so themselves.

pub mod copilot;
mod folders;

pub use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    ActivityDetection, AgentServices, AnswerError, AnswerOptions, FileTimes, Limits, Machine,
    McpConnection, OnAnswerEvent, ParsedSubagentUsage, ParsedTranscript, ParsedTranscriptWindow,
    RemoteTranscriptIndex, Retrieval, RunRelay, SessionIdSearch, SessionReading,
    SettingsChangeSpec, SpawnCommandOptions, StartRunRelay, SubagentSpawnLink,
    SubagentTranscriptSignature, SubagentUsageTurn, TranscriptSource,
};
use kangentic_agent_adapters_shared::copilot_kimi_cursor::{
    blocking, cli, json, lock, machine, text, tool_counts,
};
