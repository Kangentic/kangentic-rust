//! What a development build seeds and simulates.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::{Number, PermissionMode, Secret, SwimlaneRole};

/// Summary of a dev test-harness git-change seed (see DEV_SEED_GIT_CHANGES).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevSeedGitChangesResult {
    /// Number of repos (active worktrees + project) that were seeded.
    pub repos: Number,
    /// The seed directory created in each repo (e.g. 'seed-3').
    pub dir: String,
    /// Commits in the seed chain ahead of base, per repo (a rich commit-history browser fixture,
    /// not one giant commit).
    pub commits: Number,
    /// Distinct fixture files committed ahead of base across the whole chain, per repo.
    pub committed: Number,
    /// Files staged in the index (M/A/D/R), per repo.
    pub staged: Number,
    /// Files changed in the working tree only (M/D/U), per repo.
    pub working: Number,
}

/// Summary of a dev test-harness knowledge-graph seed (see DEV_SEED_KNOWLEDGE_GRAPH).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphResult {
    /// Synthetic conversations written.
    pub documents: Number,
    /// Chunks written across those conversations.
    pub chunks: Number,
    /// The newest of those chunks, left without vectors for the embedding drain.
    pub pending_chunks: Number,
    /// Planted topic clusters the documents were drawn from.
    pub clusters: Number,
    /// Throwaway tasks the sessions were hung off, for provenance edges.
    pub tasks: Number,
    /// Embedding width used, taken from the SELECTED model, never hardcoded.
    pub dimensions: Number,
    /// Model tag stamped on every seeded chunk.
    pub model_tag: String,
}

/// Summary of a dev test-harness REAL-index mirror (see DEV_SEED_KNOWLEDGE_GRAPH_REAL).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphRealResult {
    /// The real project the slice was copied from.
    pub source_project: String,
    pub documents: Number,
    pub chunks: Number,
    pub tasks: Number,
    pub dimensions: Number,
    /// The embedding model tag the copied vectors carry, the source's own.
    pub model_tag: String,
    /// The newest chunks, copied without their vectors for the embedding drain.
    pub pending_chunks: Number,
}

/// A real-index mirror that had nothing to copy: no real project, or no embedded index in it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevSeedKnowledgeGraphRealUnavailable {
    pub unavailable: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphDemoPlanProjectTask {
    pub key: String,
    pub title: String,
    pub description: String,
    pub labels: Vec<String>,
    pub display_id: Number,
    pub done: bool,
    pub archived: bool,
    /// The one of `other_boards` the task is on, by name. `None` is the home board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board: Option<String>,
    /// The column the task sits in, by name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lane: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub branch_name: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub base_branch: Option<Option<String>>,
    /// The task's worktree, which `kangentic_get_current_task` matches a caller's cwd against.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_path: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevSeedKnowledgeGraphDemoPlanProjectBacklogItem {
    pub title: String,
    pub description: String,
    pub priority: Number,
    pub labels: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphDemoPlanProjectSession {
    pub key: String,
    pub task_key: String,
    /// The agent's registry name; the seeder resolves its session type.
    pub agent: String,
    /// The agent's own id for its history, or null when it keeps none.
    #[serde(deserialize_with = "required")]
    pub agent_session_id: Option<String>,
    /// The directory the agent ran in, which its history is filed under.
    pub cwd: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphDemoPlanProjectBoardColumn {
    pub name: String,
    #[serde(deserialize_with = "required")]
    pub role: Option<SwimlaneRole>,
    pub color: String,
    pub icon: String,
    #[serde(deserialize_with = "required")]
    pub description: Option<String>,
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<PermissionMode>,
    pub auto_spawn: bool,
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
}

/// A board beside the home board, with its columns in order, To Do first and Done last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevSeedKnowledgeGraphDemoPlanProjectBoard {
    pub name: String,
    pub columns: Vec<DevSeedKnowledgeGraphDemoPlanProjectBoardColumn>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphDemoPlanProject {
    pub key: String,
    pub name: String,
    /// A repository whose history is the one the demo's History pane shows.
    pub path: String,
    pub default_agent: String,
    /// Home board column name to the agent the column names, as the board's own Column Manager sets it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub column_agents: Option<IndexMap<String, String>>,
    /// What the home board is called, which a project with a second board gives it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_board_name: Option<String>,
    /// The boards after the home board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other_boards: Option<Vec<DevSeedKnowledgeGraphDemoPlanProjectBoard>>,
    pub tasks: Vec<DevSeedKnowledgeGraphDemoPlanProjectTask>,
    /// Backlog items, which the task-record corpus indexes beside the tasks.
    pub backlog: Vec<DevSeedKnowledgeGraphDemoPlanProjectBacklogItem>,
    pub sessions: Vec<DevSeedKnowledgeGraphDemoPlanProjectSession>,
}

/// The web demo's sample install, as board rows for a preview to index (see
/// DEV_SEED_KNOWLEDGE_GRAPH_DEMO and scripts/capture-demo-knowledge-graph.mjs).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DevSeedKnowledgeGraphDemoPlan {
    pub projects: Vec<DevSeedKnowledgeGraphDemoPlanProject>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphDemoResultProject {
    pub key: String,
    pub project_id: String,
    /// Preview task id to dataset task id.
    pub task_keys: IndexMap<String, String>,
    /// Preview session id to dataset session id.
    pub session_keys: IndexMap<String, String>,
    /// The project's MCP server URL, as a spawn's mcp.json names it, or null when the server is
    /// off.
    #[serde(deserialize_with = "required")]
    pub mcp_url: Option<String>,
}

/// What a demo-graph seed registered: each project's id and its rows' ids, mapped to the dataset
/// keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedKnowledgeGraphDemoResult {
    pub projects: Vec<DevSeedKnowledgeGraphDemoResultProject>,
    /// The MCP server's per-launch token, sent as `X-Kangentic-Token`, or null when the server is
    /// off.
    #[serde(deserialize_with = "required")]
    pub mcp_token: Option<Secret>,
}

/// Summary of a dev test-harness usage-data seed (see DEV_SEED_USAGE_DATA).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DevSeedUsageDataResult {
    /// Synthetic finalized sessions written to usage_history (across all projects).
    pub sessions: Number,
    /// Synthetic turns written to conversation_turn_usage (across all projects).
    pub turns: Number,
    /// Days of history covered.
    pub days: Number,
    /// Registered projects seeded (descending volume per project).
    pub projects: Number,
}

/// Summary of a dev test-harness artifacts seed (see DEV_SEED_ARTIFACTS).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DevSeedArtifactsResult {
    /// Artifacts the task holds after the seed.
    pub artifacts: Number,
}

/// Summary of a dev test-harness large-conversation seed (see DEV_SEED_LARGE_CONVERSATION).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DevSeedLargeConversationResult {
    /// The throwaway task's Kangentic session record id.
    pub session_id: String,
    /// The throwaway task's id.
    pub task_id: String,
    /// Turns written by this click.
    pub turns_added: Number,
    /// Running total of turns written to the transcript file across every click for this seed.
    pub total_turns: Number,
    /// The Claude session JSONL file the turns were written to.
    pub file_path: String,
}
