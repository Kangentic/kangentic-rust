//! Tasks, their attachments, moves, links and window state.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{
    ArtifactsPlace, AutoCommandState, ChangesFileGroup, GitDiffScope, Is, LocalArtifactSummary,
    Number, OrUnknown, PRLinkStatus, PRMergeReadiness, PRState, PermissionMode, PlanApproval,
    TaskArtifact, TaskArtifactChanges, TaskArtifactInput, TaskArtifactSource,
};

string_enum! {
    /// How a task gets its agent settings.
    pub enum TaskRunMode {
        ColumnSettings = "column_settings",
        AgentOverride = "agent_override",
    }
}

string_enum! {
    /// Why a task's last spawn ran WITHOUT a worktree, i.e. in the shared project checkout.
    pub enum WorktreeSkipReason {
        Disabled = "disabled",
        NotARepo = "not-a-repo",
        NestedWorktree = "nested-worktree",
        NoCommits = "no-commits",
        RemoteAgent = "remote-agent",
        WorktreeMissing = "worktree-missing",
    }
}

/// One tracker issue a task or a Backlog item is linked to (#1317), a row of `task_issue_links`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskIssueLink {
    /// The issue's canonical link.
    pub url: String,
    /// Which tracker, as an `ARTIFACT_PLATFORMS` id, for its logo.
    pub tracker: OrUnknown<IssueTracker>,
    /// The tracker's own id: `1089`, `ENG-12`, `PROJ-4`.
    pub issue_id: String,
    /// What the card shows: `#1089`, `ENG-12`.
    pub display_id: String,
    /// Where the issue lives: `owner/repo`, `org/project`, a Jira site, a Linear workspace.
    #[serde(deserialize_with = "required")]
    pub repository: Option<String>,
    /// The issue's title, looked up when it was linked.
    #[serde(deserialize_with = "required")]
    pub title: Option<String>,
}

/// A change to a task's issue links, applied in one write with the rest of a save.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TaskIssueLinkChanges {
    /// Links already resolved by `tasks.resolveIssueLink` (or `kangentic_link_issue`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub add: Option<Vec<TaskIssueLink>>,
    /// Links to take off the task, by `url`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub display_id: Number,
    pub title: String,
    pub description: String,
    /// The tracker issues the task is linked to, in the order linked.
    pub issue_links: Vec<TaskIssueLink>,
    /// The task's artifacts, in the order added.
    pub artifacts: Vec<TaskArtifact>,
    pub swimlane_id: String,
    pub position: Number,
    #[serde(deserialize_with = "required")]
    pub agent: Option<String>,
    #[serde(deserialize_with = "required")]
    pub session_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub worktree_path: Option<String>,
    /// The directory NAME (not path) of this task's worktree, chosen exactly once and never
    /// changed.
    #[serde(deserialize_with = "required")]
    pub worktree_folder: Option<String>,
    /// Why the last spawn ran without a worktree (see `WorktreeSkipReason`).
    #[serde(deserialize_with = "required")]
    pub worktree_skip_reason: Option<OrUnknown<WorktreeSkipReason>>,
    #[serde(deserialize_with = "required")]
    pub branch_name: Option<String>,
    #[serde(deserialize_with = "required")]
    pub pr_number: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub pr_url: Option<String>,
    /// Normalized PR state from the authoritative branch->PR resolver. null when no PR is linked or
    /// it was linked before state tracking.
    #[serde(deserialize_with = "required")]
    pub pr_state: Option<OrUnknown<PRState>>,
    /// Normalized merge readiness of the linked PR (see `PRMergeReadiness`), refreshed by every
    /// resolve whose connector can judge it. null when no PR is linked, when the link predates
    /// readiness tracking, or when no resolving tier has been able to judge it yet.
    #[serde(deserialize_with = "required")]
    pub pr_merge_readiness: Option<OrUnknown<PRMergeReadiness>>,
    /// The linked PR's head commit (`PRHead.sha`), refreshed with the PR.
    #[serde(deserialize_with = "required")]
    pub pr_head_sha: Option<String>,
    /// The linked PR's head branch (`PRHead.branch`).
    #[serde(deserialize_with = "required")]
    pub pr_head_branch: Option<String>,
    /// The linked PR's head repository path when it is a fork (`PRHead.repository`), else null.
    #[serde(deserialize_with = "required")]
    pub pr_head_repository: Option<String>,
    /// Whether the viewer may push to a fork PR's head branch (`PRHead.maintainerCanPush`); null
    /// when the host does not say.
    #[serde(deserialize_with = "required")]
    pub pr_maintainer_can_push: Option<bool>,
    /// The last PR head commit that was in this checkout, in full.
    #[serde(deserialize_with = "required")]
    pub pr_head_local_sha: Option<String>,
    /// Last-captured worktree HEAD commit SHA.
    #[serde(deserialize_with = "required")]
    pub head_sha: Option<String>,
    /// The branch this task's work was actually PUSHED to, when that differs from the local
    /// `branch_name`.
    #[serde(deserialize_with = "required")]
    pub pushed_branch: Option<String>,
    /// External origin, carried through when this task was promoted from an imported backlog item.
    #[serde(deserialize_with = "required")]
    pub external_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub external_source: Option<String>,
    #[serde(deserialize_with = "required")]
    pub external_url: Option<String>,
    /// The base branch a user explicitly chose for this task.
    #[serde(deserialize_with = "required")]
    pub base_branch: Option<String>,
    /// The base branch this task's worktree was ACTUALLY cut from, recorded by `recordWorktree`
    /// from `createWorktree`'s resolution.
    #[serde(deserialize_with = "required")]
    pub resolved_base_branch: Option<String>,
    #[serde(deserialize_with = "required")]
    pub use_worktree: Option<Number>,
    pub labels: Vec<String>,
    pub priority: Number,
    /// Per-task model override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(deserialize_with = "required")]
    pub model_override: Option<String>,
    /// Per-task effort override set via the ContextBar popover or locked on first spawn or on
    /// leaving To Do (see `lockAdvancedOverridesOnFirstSpawn`).
    #[serde(deserialize_with = "required")]
    pub effort_override: Option<String>,
    /// Per-task agent override set at task creation.
    #[serde(deserialize_with = "required")]
    pub agent_override: Option<String>,
    /// Per-task permission mode override.
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    /// Per-task initial command, injected once the agent spawns for this task.
    #[serde(deserialize_with = "required")]
    pub auto_command: Option<String>,
    /// The Board Profile (`kangentic.json` `profiles`) whose per-column strategy deltas this task
    /// follows as it moves across the board.
    #[serde(deserialize_with = "required")]
    pub profile_id: Option<String>,
    /// Which of the two run modes the user chose (see `TaskRunMode`).
    pub run_mode: OrUnknown<TaskRunMode>,
    /// True when the user (or an agent, over MCP) has disabled column automations for this task: no
    /// On task enter, On agent turn end or On task exit row runs for it in any column, a move types
    /// no column message, and an Automatic Plan approval is held as Manual
    /// (`readPlanApprovalDecision`).
    pub automations_disabled: bool,
    /// The workflow this task belongs to (`Workflow.id`), or null for an ordinary task.
    #[serde(deserialize_with = "required")]
    pub workflow_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub workflow_project_id: Option<String>,
    /// The first column on this task's route.
    #[serde(deserialize_with = "required")]
    pub route_start_swimlane_id: Option<String>,
    /// The last column on the route; null means the column before Done.
    #[serde(deserialize_with = "required")]
    pub route_last_swimlane_id: Option<String>,
    /// Columns inside the route this task skips.
    pub skipped_swimlane_ids: Vec<String>,
    /// The task's Asked Waits: route columns where the workflow's step stops the card for the user
    /// once that column's agent is done.
    pub wait_swimlane_ids: Vec<String>,
    /// Where a hand placed this task's card on the Workflows canvas, or null for the automatic
    /// layout.
    #[serde(deserialize_with = "required")]
    pub canvas_x: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub canvas_y: Option<Number>,
    /// A workflow task's own plan approval, overriding its plan columns', or null to follow them
    /// (`taskPlanApproval`, `src/shared/workflows/plan-approval.ts`).
    #[serde(deserialize_with = "required")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
    pub attachment_count: Number,
    /// Outcome of this task's most recent auto_command injection - the durable half of the two
    /// sinks in `auto-command-outcome.ts` (the other being the transient `task:autoCommandResult`
    /// notice).
    #[serde(deserialize_with = "required")]
    pub auto_command_state: Option<OrUnknown<AutoCommandState>>,
    /// The command text that was attempted, joined with ' | ' when a burst carried several.
    #[serde(deserialize_with = "required")]
    pub auto_command_text: Option<String>,
    /// User-facing failure prose, set only when `auto_command_state` is 'failed'.
    #[serde(deserialize_with = "required")]
    pub auto_command_error: Option<String>,
    /// When that outcome was recorded (UTC ISO 8601).
    #[serde(deserialize_with = "required")]
    pub auto_command_at: Option<String>,
    /// Serialized `TaskDetailViewState` (JSON) persisting the task-detail dialog's layout across
    /// restarts. null until the user changes the layout once.
    #[serde(deserialize_with = "required")]
    pub detail_view_state: Option<String>,
    #[serde(deserialize_with = "required")]
    pub archived_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// The task's local artifacts (#1370), oldest first: an index of the folders under
    /// `.kangentic/artifacts/<taskId>/`, written by main on every save and delete.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_artifacts: Option<Vec<LocalArtifactSummary>>,
    /// The saved source's `repository` the task was imported from (#872), so the "already imported"
    /// check tells two sources of one provider apart.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub external_repository: Option<Option<String>>,
}

string_enum! {
    pub enum TaskDetailViewStateChangesViewMode {
        Split = "split",
        Expanded = "expanded",
    }
}

/// Per-task detail-dialog layout, persisted as a JSON blob in `tasks.detail_view_state` and
/// hydrated back into the session store on task load so reopening a task restores its layout across
/// app restarts.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskDetailViewState {
    /// Terminal / right-panel split ratio (0.25-0.75).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub divider_ratio: Option<Number>,
    /// Changes side panel open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_open: Option<bool>,
    /// Browser side panel open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_open: Option<bool>,
    /// Artifacts view open (#1370).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts_open: Option<bool>,
    /// The local artifact the Artifacts view shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts_selected: Option<String>,
    /// Where the Artifacts view was in the artifact it last showed, restored flat on the next open.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts_place: Option<ArtifactsPlace>,
    /// The notes written but not yet sent, per artifact id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts_notes: Option<IndexMap<String, Value>>,
    /// What is typed in an artifact's fields and not sent, per artifact id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts_typed: Option<IndexMap<String, Value>>,
    /// Selected commit OID in the Changes panel's history browser.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_selected_commit: Option<String>,
    /// Manually-set commit-history region height (px) in the Changes panel's vertical split.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_history_height: Option<Number>,
    /// Changes panel split-vs-expanded mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_view_mode: Option<OrUnknown<TaskDetailViewStateChangesViewMode>>,
    /// Selected diff file path in the Changes panel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_selected_file: Option<String>,
    /// Which Working group the selected file was picked from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_selected_group: Option<OrUnknown<ChangesFileGroup>>,
    /// Reviewed (viewed) diff file paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_viewed_files: Option<Vec<String>>,
    /// Live diff scope (working / staged / branch).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_scope: Option<OrUnknown<GitDiffScope>>,
    /// Manually-set file-tree width (px) in the Changes panel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changes_file_tree_width: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskAttachment {
    pub id: String,
    pub task_id: String,
    pub filename: String,
    pub file_path: String,
    pub media_type: String,
    pub size_bytes: Number,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskCreateInputPendingAttachment {
    pub filename: String,
    pub data: String,
    pub media_type: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskCreateInput {
    pub title: String,
    pub description: String,
    #[serde(rename = "swimlane_id")]
    pub swimlane_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    /// External origin carried through when promoting an imported backlog item, so import dedup
    /// survives promotion.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_repository: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_url: Option<String>,
    /// Issues the task starts linked to (see `Task.issue_links`): a promoted Backlog item's, or a
    /// task moved from another project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issue_links: Option<Vec<TaskIssueLink>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub use_worktree: Option<Option<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_branch_name: Option<String>,
    #[serde(
        rename = "model_override",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_override: Option<Option<String>>,
    #[serde(
        rename = "effort_override",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort_override: Option<Option<String>>,
    #[serde(
        rename = "agent_override",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_override: Option<Option<String>>,
    #[serde(
        rename = "permission_mode",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    /// MCP-only initial command, injected once the agent spawns for this task.
    #[serde(
        rename = "auto_command",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_command: Option<Option<String>>,
    /// Board Profile to ride (see `Task.profile_id`).
    #[serde(
        rename = "profile_id",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub profile_id: Option<Option<String>>,
    /// Which run mode the task was authored in (see `Task.run_mode`).
    #[serde(rename = "run_mode", skip_serializing_if = "Option::is_none")]
    pub run_mode: Option<OrUnknown<TaskRunMode>>,
    /// Create the task with its column automations paused (see `Task.automations_disabled`).
    #[serde(
        rename = "automations_disabled",
        skip_serializing_if = "Option::is_none"
    )]
    pub automations_disabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_attachments: Option<Vec<TaskCreateInputPendingAttachment>>,
    /// Artifacts the task starts with (see `Task.artifacts`), beside any link its description
    /// carries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<Vec<TaskArtifactInput>>,
    /// Who names `artifacts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifact_source: Option<OrUnknown<TaskArtifactSource>>,
    /// Links already taken off this task (`artifactKey`s), so the description's own links among
    /// them are not detected back as the task is created.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dismissed_artifacts: Option<Vec<String>>,
    /// Preserve an original creation timestamp (UTC ISO 8601) instead of stamping "now".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// Workflow membership and route, for a task a workflow's Start creates (see
    /// `Task.workflow_id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<TaskWorkflowMembership>,
}

/// The workflow columns of a task, written together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskWorkflowMembership {
    pub workflow_id: String,
    pub workflow_project_id: String,
    #[serde(deserialize_with = "required")]
    pub route_start_swimlane_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub route_last_swimlane_id: Option<String>,
    pub skipped_swimlane_ids: Vec<String>,
    /// Its Asked Waits (`Task.wait_swimlane_ids`).
    pub wait_swimlane_ids: Vec<String>,
    #[serde(deserialize_with = "required")]
    pub canvas_x: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub canvas_y: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskUpdateInput {
    pub id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_override: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_override: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort_override: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swimlane_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Number>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub session_id: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub worktree_path: Option<Option<String>>,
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
    pub pr_number: Option<Option<Number>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_url: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_state: Option<Option<OrUnknown<PRState>>>,
    /// Normalized merge readiness of the linked PR (see `Task.pr_merge_readiness`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_merge_readiness: Option<Option<OrUnknown<PRMergeReadiness>>>,
    /// The linked PR's head (see `Task.pr_head_sha` and its siblings).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_head_sha: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_head_branch: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_head_repository: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_maintainer_can_push: Option<Option<bool>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pr_head_local_sha: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub head_sha: Option<Option<String>>,
    /// The branch the work was pushed to when it differs from `branch_name` (see
    /// `Task.pushed_branch`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub pushed_branch: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub base_branch: Option<Option<String>>,
    /// The base the worktree was actually cut from (see `Task.resolved_base_branch`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub resolved_base_branch: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub use_worktree: Option<Option<Number>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Number>,
    /// Board Profile to ride (see `Task.profile_id`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub profile_id: Option<Option<String>>,
    /// Which run mode the task runs in (see `Task.run_mode`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_mode: Option<OrUnknown<TaskRunMode>>,
    /// Pause or resume column automations for the task (see `Task.automations_disabled`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automations_disabled: Option<bool>,
    /// Add, remove or rename the task's artifacts (see `Task.artifacts`).
    #[serde(rename = "artifactChanges", skip_serializing_if = "Option::is_none")]
    pub artifact_changes: Option<TaskArtifactChanges>,
    /// Link or unlink tracker issues (see `Task.issue_links`).
    #[serde(rename = "issueLinkChanges", skip_serializing_if = "Option::is_none")]
    pub issue_link_changes: Option<TaskIssueLinkChanges>,
}

impl TaskUpdateInput {
    /// The change of a task that changes nothing, to fill in with `..`.
    #[must_use]
    pub fn no_change(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            agent_override: None,
            model_override: None,
            effort_override: None,
            permission_mode: None,
            title: None,
            description: None,
            swimlane_id: None,
            position: None,
            agent: None,
            session_id: None,
            worktree_path: None,
            branch_name: None,
            pr_number: None,
            pr_url: None,
            pr_state: None,
            pr_merge_readiness: None,
            pr_head_sha: None,
            pr_head_branch: None,
            pr_head_repository: None,
            pr_maintainer_can_push: None,
            pr_head_local_sha: None,
            head_sha: None,
            pushed_branch: None,
            base_branch: None,
            resolved_base_branch: None,
            use_worktree: None,
            labels: None,
            priority: None,
            profile_id: None,
            run_mode: None,
            automations_disabled: None,
            artifact_changes: None,
            issue_link_changes: None,
        }
    }
}

string_enum! {
    /// Why pasted text cannot be linked as an issue.
    pub enum IssueLinkRefusal {
        Empty = "empty",
        OwnPullRequest = "own-pull-request",
        NotAnIssue = "not-an-issue",
        NoRemote = "no-remote",
        NotFound = "not-found",
    }
}

/// Result of `IPC.TASK_RESOLVE_ISSUE_LINK`: an issue to link, or why it cannot be.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ResolveIssueLinkResult {
    Ok {
        ok: Is<true>,
        link: TaskIssueLink,
    },
    Failed {
        ok: Is<false>,
        refusal: IssueLinkRefusal,
        message: String,
    },
}

/// Result of `IPC.TASK_RESOLVE_PR` - the on-demand branch->PR resolver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskResolvePrResult {
    /// The task after resolution (latest pr_url/pr_number/pr_state/pr_merge_readiness), or null if
    /// not found.
    #[serde(deserialize_with = "required")]
    pub task: Option<Task>,
    /// True when the task now has a linked PR (whether or not it changed this call).
    pub linked: bool,
    /// Why the resolve ended this way - lets the UI/MCP show an accurate message.
    pub reason: PRLinkStatus,
    /// Detail for `resolver-unavailable` / `transient-error`, written by whichever connector
    /// degraded (or by the registry when no connector owns the remote).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Input for `IPC.TASK_SET_RUNTIME_OVERRIDE`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSetRuntimeOverrideInput {
    pub task_id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<Option<String>>,
}

string_enum! {
    pub enum TaskSetRuntimeOverrideResultOkMode {
        Restart = "restart",
        Persisted = "persisted",
    }
}

/// Result of `IPC.TASK_SET_RUNTIME_OVERRIDE`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TaskSetRuntimeOverrideResult {
    Ok {
        ok: Is<true>,
        mode: TaskSetRuntimeOverrideResultOkMode,
    },
    Failed {
        ok: Is<false>,
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSwitchBranchInput {
    pub task_id: String,
    pub new_base_branch: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enable_worktree: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUpdateFromBaseInput {
    pub task_id: String,
}

string_enum! {
    pub enum TaskUpdateFromBaseResultFixedBaseBaseKind {
        Tag = "tag",
        Commit = "commit",
    }
}

/// Outcome of the explicit "Pull from <base>" task action: fetch the task's effective base, then
/// fast-forward the task's worktree from `origin/<base>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum TaskUpdateFromBaseResult {
    FixedBase {
        base_branch: String,
        base_kind: TaskUpdateFromBaseResultFixedBaseBaseKind,
    },
    Updated {
        base_branch: String,
        commit_count: Number,
    },
    AlreadyUpToDate {
        base_branch: String,
    },
    CannotFf {
        base_branch: String,
        ahead: Number,
        behind: Number,
    },
    DirtyTree {
        base_branch: String,
    },
    FetchFailed {
        base_branch: String,
        reason: String,
    },
    NoRemote {
        base_branch: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskMoveInput {
    pub task_id: String,
    pub target_swimlane_id: String,
    /// The raw `position` to take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_position: Option<Number>,
}

string_enum! {
    /// Who moved a task into a column, as `task_moves` records it.
    pub enum TaskMoveRecordOrigin {
        Renderer = "renderer",
        Agent = "agent",
        Mobile = "mobile",
        AutoMove = "auto-move",
        Workflow = "workflow",
        Automation = "automation",
        Rollback = "rollback",
        Unarchive = "unarchive",
        Create = "create",
    }
}

/// What a repository write that moves a task records about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskMoveProvenance {
    pub origin: OrUnknown<TaskMoveRecordOrigin>,
    /// A short why, when the mover knows one ("Back for revisions", "Step done").
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub reason: Option<Option<String>>,
    /// An agent's move the owner asked for: any Command Terminal's or any from a client outside
    /// Kangentic, which names no session (#1150), or one made in a turn the owner started, whose
    /// turn holds a message the owner typed, not one Kangentic typed (`turnStartedByOwner`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_requested: Option<bool>,
}

/// "blocked waits for blocker to reach Done".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskLink {
    pub id: String,
    pub workflow_id: String,
    pub blocker_project_id: String,
    pub blocker_task_id: String,
    pub blocked_project_id: String,
    pub blocked_task_id: String,
    pub created_at: String,
}

/// One `task_moves` row: a task entering a column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskMoveRecord {
    pub id: String,
    pub task_id: String,
    /// Null when the task was born into the column.
    #[serde(deserialize_with = "required")]
    pub from_swimlane_id: Option<String>,
    pub to_swimlane_id: String,
    pub origin: OrUnknown<TaskMoveRecordOrigin>,
    #[serde(deserialize_with = "required")]
    pub reason: Option<String>,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskUnarchiveInput {
    pub id: String,
    pub target_swimlane_id: String,
    /// Where in the target lane the restored task lands, as an index into the lane's position
    /// order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Number>,
}

/// Some of the archived tasks, newest first, plus the authoritative total archived count: a page of
/// the phone's Done column, and the base of the board's own preview below.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedTasksPreview {
    pub total_count: Number,
    pub tasks: Vec<Task>,
}

/// Result of `tasks.listArchivedPreview(limit)`: the newest `limit` archived tasks of each board.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardArchivedPreview {
    pub total_count: Number,
    pub tasks: Vec<Task>,
    /// How many archived tasks NOT in `tasks` carry each label, so the board can list and count
    /// every label without loading those tasks.
    pub older_label_counts: Vec<(String, Number)>,
    /// How many of those tasks each board has. A board whose every task is in `tasks` is absent.
    #[serde(default)]
    pub older_count_by_board: IndexMap<String, Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskBulkDeleteFailure {
    pub id: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskBulkDeleteResult {
    pub deleted: Number,
    pub failures: Vec<TaskBulkDeleteFailure>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskBulkDeleteProgress {
    pub completed: Number,
    pub total: Number,
    pub failures: Vec<TaskBulkDeleteFailure>,
}

string_enum! {
    /// The trackers an issue link can point into.
    pub enum IssueTracker {
        Github = "github",
        Azuredevops = "azuredevops",
        Jira = "jira",
        Linear = "linear",
        Gitlab = "gitlab",
        Trello = "trello",
        Bitbucket = "bitbucket",
    }
}
