//! Search.

use serde::{Deserialize, Serialize};

use crate::json::required;
use crate::text_enum::string_enum;
use crate::{Number, ValueLocation};

string_enum! {
    pub enum SearchRequestScope {
        Current = "current",
        All = "all",
    }
}

string_enum! {
    pub enum SearchRequestMode {
        Keyword = "keyword",
        Smart = "smart",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub query: String,
    pub scope: SearchRequestScope,
    pub current_project_id: String,
    /// Retrieval mode for conversation hits. 'keyword' (default) = lexical FTS5; 'smart' = hybrid
    /// lexical + semantic (falls back to lexical when the semantic layer is unavailable).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<SearchRequestMode>,
}

string_enum! {
    pub enum SearchHitTaskSnippetField {
        Title = "title",
        Description = "description",
    }
}

string_enum! {
    pub enum SearchHitBacklogSnippetField {
        Title = "title",
        Description = "description",
    }
}

string_enum! {
    pub enum SearchHitConversationMatchKind {
        Lexical = "lexical",
        Semantic = "semantic",
        Hybrid = "hybrid",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SearchHit {
    Task {
        project_id: String,
        project_name: String,
        snippet: String,
        match_start: Number,
        match_end: Number,
        task_id: String,
        display_id: Number,
        task_title: String,
        archived: bool,
        snippet_field: SearchHitTaskSnippetField,
    },
    Backlog {
        project_id: String,
        project_name: String,
        snippet: String,
        match_start: Number,
        match_end: Number,
        backlog_id: String,
        backlog_title: String,
        snippet_field: SearchHitBacklogSnippetField,
    },
    SessionEvent {
        project_id: String,
        project_name: String,
        snippet: String,
        match_start: Number,
        match_end: Number,
        task_id: String,
        task_title: String,
        session_id: String,
        agent_name: String,
        event_ts: Number,
        event_key: String,
        event_type: String,
    },
    Project {
        project_id: String,
        project_name: String,
        snippet: String,
        match_start: Number,
        match_end: Number,
        /// The project's folder as `location` names it: on a remote project, the host's path.
        project_path: String,
        location: ValueLocation,
    },
    Conversation {
        project_id: String,
        project_name: String,
        snippet: String,
        match_start: Number,
        match_end: Number,
        /// Owning task, or null for a session whose task row was removed.
        #[serde(deserialize_with = "required")]
        task_id: Option<String>,
        task_title: String,
        /// Kangentic session id (sessions.id); the conversation-viewer anchor.
        session_id: String,
        agent_name: String,
        /// memory_chunks.id of the matched chunk; step-2 fetch / context expansion key.
        chunk_id: Number,
        /// TranscriptEntry uuid the matched chunk starts at; the scroll-to target.
        #[serde(deserialize_with = "required")]
        turn_uuid: Option<String>,
        /// Dominant role of the matched chunk: 'user' | 'assistant' | 'tool_result' | 'system' |
        /// 'mixed'.
        turn_kind: String,
        /// Epoch ms of the matched turn; scroll-to ts fallback + relative-time display.
        #[serde(deserialize_with = "required")]
        turn_ts: Option<Number>,
        /// Relevance, higher = better.
        score: Number,
        /// How the hit was produced.
        match_kind: SearchHitConversationMatchKind,
        /// True when this session has a live agent right now (sessions.status running/queued).
        session_active: bool,
        /// How many chunks in this conversation matched.
        match_count: Number,
    },
}

string_enum! {
    pub enum SearchHitKind {
        Task = "task",
        Backlog = "backlog",
        SessionEvent = "session_event",
        Project = "project",
        Conversation = "conversation",
    }
}
