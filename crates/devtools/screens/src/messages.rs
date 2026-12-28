//! What the test panel asks the core. Only a preview answers these: `window.electronAPI.dev` in the original.

use kangentic_core_link::Request;
use kangentic_shared_types::{
    DevSeedArtifactsResult, DevSeedGitChangesResult, DevSeedKnowledgeGraphOptions,
    DevSeedKnowledgeGraphRealOptions, DevSeedKnowledgeGraphRealOutcome,
    DevSeedKnowledgeGraphResult, DevSeedLargeConversationResult, DevSeedUsageDataResult, Number,
    Project, ipc,
};
use serde::{Deserialize, Serialize};

/// `dev.createEphemeralProject`: adds a throwaway project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreateEphemeralProject {}

impl Request for CreateEphemeralProject {
    const NAME: &'static str = ipc::DEV_CREATE_EPHEMERAL_PROJECT;
    type Answer = Project;
}

/// `dev.seedGitChanges`: changes files in each of these throwaway repositories.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedGitChanges {
    pub target_paths: Vec<String>,
}

impl Request for SeedGitChanges {
    const NAME: &'static str = ipc::DEV_SEED_GIT_CHANGES;
    type Answer = DevSeedGitChangesResult;
}

/// `dev.seedLargeConversation`: a made-up conversation of this many turns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedLargeConversation {
    pub count: Number,
}

impl Request for SeedLargeConversation {
    const NAME: &'static str = ipc::DEV_SEED_LARGE_CONVERSATION;
    type Answer = DevSeedLargeConversationResult;
}

/// `dev.seedUsageData`: made-up usage of this many days, in every project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedUsageData {
    pub days: Number,
}

impl Request for SeedUsageData {
    const NAME: &'static str = ipc::DEV_SEED_USAGE_DATA;
    type Answer = DevSeedUsageDataResult;
}

/// `dev.seedArtifacts`: one artifact of each kind for a task.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedArtifacts {
    pub project_id: String,
    pub task_id: String,
}

impl Request for SeedArtifacts {
    const NAME: &'static str = ipc::DEV_SEED_ARTIFACTS;
    type Answer = DevSeedArtifactsResult;
}

/// `dev.simulateLowMemory`: every reading of the computer's memory says it is low, or no longer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulateLowMemory {
    pub on: bool,
}

impl Request for SimulateLowMemory {
    const NAME: &'static str = ipc::DEV_SIMULATE_LOW_MEMORY;
    type Answer = ();
}

/// `dev.seedKnowledgeGraph`: made-up conversations in clusters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedKnowledgeGraph {
    pub options: DevSeedKnowledgeGraphOptions,
}

impl Request for SeedKnowledgeGraph {
    const NAME: &'static str = ipc::DEV_SEED_KNOWLEDGE_GRAPH;
    type Answer = DevSeedKnowledgeGraphResult;
}

/// `dev.seedKnowledgeGraphReal`: a copy of the index of the project the preview was started from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeedKnowledgeGraphReal {
    pub options: DevSeedKnowledgeGraphRealOptions,
}

impl Request for SeedKnowledgeGraphReal {
    const NAME: &'static str = ipc::DEV_SEED_KNOWLEDGE_GRAPH_REAL;
    type Answer = DevSeedKnowledgeGraphRealOutcome;
}
