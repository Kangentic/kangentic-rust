//! What the service asks the search worker to do, and what it answers.

use kangentic_shared_content::retrieval::answer_agent::CodeSweepPlan;
use kangentic_shared_types::{
    KnowledgeGraphIndexCorpusSummary, KnowledgeGraphSummaryCounts, Number, SummaryChoice,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::remote_targets::RemoteTargets;
use crate::worker::calls::request;

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes the field by reference"
)]
const fn is_false(value: &bool) -> bool {
    !*value
}

/// How a sweep finds the documents of sessions that are gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Purge {
    /// By what the index says it read.
    State,
    /// By its passages too.
    Chunks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeStep {
    pub project_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitStep {
    pub project_path: String,
    pub base_branch: String,
    /// Whether it may read the whole branch now.
    pub allow_full_read: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeStep {
    pub plan: CodeSweepPlan,
    pub project_path: Option<String>,
    pub base_branch: String,
    pub allow_full_read: bool,
}

/// What a sweep does. It leaves out what is not set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct IndexSweepSteps {
    /// Deletes vectors whose passage is gone.
    #[serde(skip_serializing_if = "is_false")]
    pub reconcile_vec: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub purge: Option<Purge>,
    #[serde(skip_serializing_if = "is_false")]
    pub conversations: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub command_terminals: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub tasks: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes: Option<ChangeStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub commits: Option<CommitStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<CodeStep>,
}

/// Brings the index of a project up to date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSweep {
    pub project_id: String,
    /// What [`CancelJob`] names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    #[serde(flatten)]
    pub steps: IndexSweepSteps,
    pub remote_targets: RemoteTargets,
}
request!(IndexSweep, "index.sweep" => IndexSweepResult);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskSweepResult {
    pub indexed: u64,
    pub removed: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChangeSweepResult {
    pub indexed: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitSweepResult {
    pub indexed: u64,
    pub removed: u64,
    /// Commits that are tied to a task now.
    pub relinked: u64,
    /// The whole branch has to be read, and that was not allowed yet.
    pub deferred: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CodeSweepResult {
    pub indexed: u64,
    pub removed: u64,
    pub deferred: bool,
}

/// What each step did. None for one that was left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexSweepResult {
    pub purged: u64,
    pub tasks: Option<TaskSweepResult>,
    pub changes: Option<ChangeSweepResult>,
    pub commits: Option<CommitSweepResult>,
    pub code: Option<CodeSweepResult>,
}

/// Reads one session's conversation again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexSession {
    pub project_id: String,
    pub session_id: String,
    pub subagents: bool,
    pub changes: Option<ChangeStep>,
    pub remote_targets: RemoteTargets,
}
request!(IndexSession, "index.session" => Value);

/// Reads one Command Terminal conversation again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexCommandTerminalConversation {
    pub project_id: String,
    pub agent_session_id: String,
    pub remote_targets: RemoteTargets,
}
request!(IndexCommandTerminalConversation, "index.commandTerminalConversation" => Value);

/// Copies a conversation into the project's database.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSession {
    pub project_id: String,
    pub session_id: String,
    pub remote_targets: RemoteTargets,
}
request!(ArchiveSession, "archive.session" => Value);

/// Drops the copies no session names, then copies every conversation that is behind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveSweep {
    pub project_id: String,
    pub job_id: String,
    pub remote_targets: RemoteTargets,
}
request!(ArchiveSweep, "archive.sweep" => ArchiveSweepResult);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ArchiveSweepResult {
    pub archived: u64,
    pub purged: u64,
}

/// Stops a job of the worker between two of its steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CancelJob {
    pub job_id: String,
}
request!(CancelJob, "job.cancel" => Value);

/// Turns the transcripts of older releases into the format of today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConvertLegacyTranscripts {
    pub project_id: String,
    /// Where a transcript that is in the wrong project may belong.
    pub other_project_ids: Vec<String>,
    pub job_id: String,
}
request!(ConvertLegacyTranscripts, "transcripts.convertLegacy" => ConvertedTranscripts);

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConvertedTranscripts {
    pub converted: u64,
    /// Those that went to their own project.
    pub moved: u64,
    pub bytes: Number,
}

/// Moves the vectors into the layout of today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrateVecLayout {
    pub project_id: String,
    pub job_id: String,
}
request!(MigrateVecLayout, "vec.migrateLayout" => Value);

/// Builds the missing indexes of large tables once nobody writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildIndexesWhenQuiet {
    pub project_id: String,
    pub job_id: String,
}
request!(BuildIndexesWhenQuiet, "index.buildWhenQuiet" => Value);

/// Names what the summaries of a project are made of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadSummaryFingerprint {
    pub project_id: String,
}
request!(ReadSummaryFingerprint, "summary.fingerprint" => Option<String>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadTaskSummary {
    pub project_id: String,
    pub task_id: String,
}
request!(ReadTaskSummary, "summary.forTask" => Option<String>);

/// How many summaries a rebuild would have written again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanRebuild {
    pub project_ids: Vec<String>,
    pub choice: SummaryChoice,
}
request!(PlanRebuild, "index.rebuildPlan" => kangentic_shared_types::KnowledgeGraphRebuildPlan);

/// Empties the index of these projects, so that the sweeps fill it again.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuildIndex {
    pub project_ids: Vec<String>,
    /// Who writes the summaries now. None leaves them.
    pub choice: Option<SummaryChoice>,
}
request!(RebuildIndex, "index.rebuild" => RebuiltIndex);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuiltIndex {
    pub summaries_to_rewrite: Number,
    /// The projects whose index was emptied.
    pub reset: Vec<String>,
}

/// Reads what the index of each project holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadIndexStatus {
    pub project_ids: Vec<String>,
    pub model_tag: String,
    pub semantic: bool,
    pub summaries: bool,
}
request!(ReadIndexStatus, "status.indexAll" => IndexStatus);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectIndexRead {
    pub project_id: String,
    pub corpora: Vec<KnowledgeGraphIndexCorpusSummary>,
    pub summaries: KnowledgeGraphSummaryCounts,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStatus {
    /// Whether the search by meaning can run.
    pub has_vec: bool,
    pub projects: Vec<ProjectIndexRead>,
    /// Why it cannot.
    #[serde(default)]
    pub vec_error: Option<String>,
}
