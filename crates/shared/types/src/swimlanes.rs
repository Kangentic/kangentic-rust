//! Columns.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::{Is, present, required};
use crate::text_enum::string_enum;
use crate::{AutomationTaskFilter, Number, OrUnknown, PermissionMode, Secret};

string_enum! {
    pub enum SwimlaneRole {
        Todo = "todo",
        Done = "done",
    }
}

string_enum! {
    /// Which session track a task runs on when it enters a column.
    pub enum SessionTarget {
        /// The default: the task's main conversation, resumed as the task moves between normal columns.
        Main = "main",
        /// This column's own separate session, resumed on its own and keyed by the swimlane id.
        Isolated = "isolated",
    }
}

string_enum! {
    /// What a column does with its target session track on entry.
    pub enum SessionSpawnStrategy {
        /// The default: resume the track's session if one exists for this (task, target), else spawn a
        /// fresh one.
        CreateOrResume = "create_or_resume",
        /// Always spawn a fresh session on entry, retiring the prior one for that (task, target).
        AlwaysSpawnNew = "always_spawn_new",
    }
}

string_enum! {
    /// Who answers a plan column's plan approval prompt (Claude's ExitPlanMode).
    pub enum PlanApproval {
        /// Kangentic approves it, for an agent that declares `supportsPlanAutoApproval`.
        Automatic = "automatic",
        /// The default: the user approves each plan in the agent's terminal.
        Manual = "manual",
    }
}

/// One board of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectBoard {
    pub id: String,
    /// Null until the project has a second board, since a lone board shows no name.
    #[serde(deserialize_with = "required")]
    pub name: Option<String>,
    pub position: Number,
    /// The board a column with no board of its own is on, whatever its position. Exactly one per project.
    pub is_home: bool,
    pub created_at: String,
}

/// A board that was just made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreatedProjectBoard {
    pub board: ProjectBoard,
    /// The project's home board had no name and was named for this.
    pub named_first_board: bool,
    /// What a copy left out or may not run, in English for an agent's reply.
    pub notes: Vec<String>,
    /// Why `kangentic.json` was not written. The board exists either way.
    #[serde(deserialize_with = "required")]
    pub not_saved_reason: Option<String>,
}

/// What a new board is made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBoardCreateInput {
    pub name: String,
    /// The board to copy. Without one the new board has a To Do and a Done column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_board_id: Option<String>,
}

/// A board with its new name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamedProjectBoard {
    pub board: ProjectBoard,
    /// Why `kangentic.json` was not written. The board has its name either way.
    #[serde(deserialize_with = "required")]
    pub not_saved_reason: Option<String>,
}

/// The boards have their new order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReorderedProjectBoards {
    /// Why `kangentic.json` was not written. The boards have the order either way.
    #[serde(deserialize_with = "required")]
    pub not_saved_reason: Option<String>,
}

/// A task that keeps its board, because an agent works on it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBoardTaskWithAgent {
    pub display_id: Number,
    pub title: String,
}

/// Why a board was not deleted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum ProjectBoardDeleteBlock {
    /// A project keeps at least one.
    LastBoard,
    Agents {
        tasks: Vec<ProjectBoardTaskWithAgent>,
    },
    /// Workflows that are not done have a task on it, or plan one there.
    Workflows {
        titles: Vec<String>,
    },
    /// One of its tasks could not be deleted. The ones before it are gone.
    TaskFailed {
        display_id: Number,
        reason: String,
    },
    TasksAdded,
}

/// How the delete of a board ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum ProjectBoardDeleteResult {
    Deleted {
        deleted: Is<true>,
        /// Why `kangentic.json` was not written. The board is gone either way.
        #[serde(deserialize_with = "required")]
        not_saved_reason: Option<String>,
    },
    /// The board is kept.
    Kept {
        deleted: Is<false>,
        block: ProjectBoardDeleteBlock,
        /// How many of its tasks went before the delete stopped.
        deleted_task_count: usize,
    },
}

/// A board as a list of columns from several boards names it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardName {
    pub id: String,
    /// Null for a lone board nobody named.
    #[serde(deserialize_with = "required")]
    pub name: Option<String>,
}

/// A board as the project sidebar lists it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBoardSummary {
    pub id: String,
    /// Null for a lone board nobody named.
    #[serde(deserialize_with = "required")]
    pub name: Option<String>,
    /// The board a task or column goes to when nothing names one. Reordering the boards never changes it.
    pub is_home: bool,
    /// Every task on it, the ones in Done included: what deleting the board deletes.
    pub task_count: Number,
}

/// One project's boards in order, and which board each task with a session is on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectBoards {
    pub boards: Vec<ProjectBoardSummary>,
    /// Empty while the project has one board.
    pub board_id_by_task_id: IndexMap<String, String>,
}

/// Every registered project's boards, keyed by project id. One whose database cannot be read is absent.
pub type BoardsByProject = IndexMap<String, ProjectBoards>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Swimlane {
    pub id: String,
    /// The board the column is on. Empty only for a column that no database gave, such as one of an example page.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub board_id: String,
    pub name: String,
    /// Free-form description of the column's purpose.
    #[serde(deserialize_with = "required")]
    pub description: Option<String>,
    #[serde(deserialize_with = "required")]
    pub role: Option<OrUnknown<SwimlaneRole>>,
    pub position: Number,
    pub color: String,
    #[serde(deserialize_with = "required")]
    pub icon: Option<String>,
    pub is_archived: bool,
    pub is_ghost: bool,
    #[serde(deserialize_with = "required")]
    pub permission_mode: Option<OrUnknown<PermissionMode>>,
    pub auto_spawn: bool,
    #[serde(deserialize_with = "required")]
    pub auto_command: Option<String>,
    /// When this column's auto_command fires (see AutoCommandMode).
    pub auto_command_mode: OrUnknown<AutoCommandMode>,
    /// Whether the column's built-in "Send first message" row is on
    /// (src/shared/automations/first-message.ts).
    pub first_message_enabled: bool,
    /// That row's message, with template variables.
    #[serde(deserialize_with = "required")]
    pub first_message: Option<String>,
    /// That row's Condition Task lines, checked in code against the task.
    #[serde(deserialize_with = "required")]
    pub first_message_filter: Option<AutomationTaskFilter>,
    /// That row's Condition Agent evaluation, asked in the enter group's one Condition call.
    #[serde(deserialize_with = "required")]
    pub first_message_condition: Option<String>,
    #[serde(deserialize_with = "required")]
    pub plan_exit_target_id: Option<String>,
    /// Who approves a plan in this column (see PlanApproval).
    pub plan_approval: OrUnknown<PlanApproval>,
    #[serde(deserialize_with = "required")]
    pub agent_override: Option<String>,
    /// Free-form model identifier (e.g. "opus", "sonnet", "claude-opus-4-7").
    #[serde(deserialize_with = "required")]
    pub model_override: Option<String>,
    /// Adapter-specific effort/reasoning level (e.g. Claude's "low" | "medium" | "high" | "xhigh" |
    /// "max").
    #[serde(deserialize_with = "required")]
    pub effort_override: Option<String>,
    pub handoff_context: bool,
    /// Which session track a task runs on in this column (see SessionTarget).
    pub session_target: OrUnknown<SessionTarget>,
    /// What to do with that track on entry (see SessionSpawnStrategy).
    pub session_spawn_strategy: OrUnknown<SessionSpawnStrategy>,
    /// How many agents run in this column at once.
    #[serde(deserialize_with = "required")]
    pub max_agents: Option<Number>,
    pub created_at: String,
}

string_enum! {
    /// When a column's `auto_command` is delivered to the agent.
    pub enum AutoCommandMode {
        Immediate = "immediate",
        Deferred = "deferred",
    }
}

string_enum! {
    /// Terminal state of one auto_command delivery.
    pub enum AutoCommandState {
        Confirmed = "confirmed",
        Unconfirmed = "unconfirmed",
        Escalated = "escalated",
        Failed = "failed",
        Cancelled = "cancelled",
    }
}

/// Payload of the `task:autoCommandResult` push event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoCommandResultNotice {
    pub task_id: String,
    pub task_title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub state: OrUnknown<AutoCommandState>,
    /// The command text that was attempted.
    pub command: String,
    /// Set when `state` is 'failed'; already user-facing prose.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Unsent text that was cleared off the prompt to make room, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub discarded_draft: Option<String>,
    /// True when delivery interrupted a turn the agent was in the middle of.
    pub interrupted_turn: bool,
    /// True when delivery only succeeded by restarting the session.
    pub escalated: bool,
}

string_enum! {
    pub enum ActionType {
        CreateWorktree = "create_worktree",
        SpawnAgent = "spawn_agent",
        SendCommand = "send_command",
        CreatePr = "create_pr",
        RunScript = "run_script",
        CleanupWorktree = "cleanup_worktree",
        KillSession = "kill_session",
        Webhook = "webhook",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Action {
    pub id: String,
    pub name: String,
    pub r#type: OrUnknown<ActionType>,
    pub config_json: String,
    pub created_at: String,
}

string_enum! {
    pub enum ActionConfigWorkingDir {
        Worktree = "worktree",
        Project = "project",
    }
}

string_enum! {
    pub enum ActionConfigMethod {
        Get = "GET",
        Post = "POST",
        Put = "PUT",
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_branch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub copy_files: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub non_interactive: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<OrUnknown<ActionConfigWorkingDir>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<OrUnknown<ActionConfigMethod>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Secret>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwimlaneTransition {
    pub id: String,
    pub from_swimlane_id: String,
    pub to_swimlane_id: String,
    pub action_id: String,
    pub execution_order: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwimlaneCreateInput {
    /// The board to put the column on. The project's home board when it is left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_id: Option<String>,
    pub name: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_spawn: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_command: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_command_mode: Option<OrUnknown<AutoCommandMode>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_message_enabled: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_message: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_message_filter: Option<Option<AutomationTaskFilter>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_message_condition: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan_exit_target_id: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_context: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_target: Option<OrUnknown<SessionTarget>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_spawn_strategy: Option<OrUnknown<SessionSpawnStrategy>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_agents: Option<Option<Number>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_archived: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SwimlaneUpdateInput {
    pub id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan_exit_target_id: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_archived: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_ghost: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_spawn: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_command: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_command_mode: Option<OrUnknown<AutoCommandMode>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_message_enabled: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_message: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_message_filter: Option<Option<AutomationTaskFilter>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub first_message_condition: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_context: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_target: Option<OrUnknown<SessionTarget>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_spawn_strategy: Option<OrUnknown<SessionSpawnStrategy>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_agents: Option<Option<Number>>,
}

impl SwimlaneUpdateInput {
    /// The change of a column that changes nothing, to fill in with `..`.
    #[must_use]
    pub fn no_change(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            plan_exit_target_id: None,
            name: None,
            description: None,
            color: None,
            icon: None,
            position: None,
            is_archived: None,
            is_ghost: None,
            permission_mode: None,
            auto_spawn: None,
            auto_command: None,
            auto_command_mode: None,
            first_message_enabled: None,
            first_message: None,
            first_message_filter: None,
            first_message_condition: None,
            plan_approval: None,
            agent_override: None,
            model_override: None,
            effort_override: None,
            handoff_context: None,
            session_target: None,
            session_spawn_strategy: None,
            max_agents: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionCreateInput {
    pub name: String,
    pub r#type: OrUnknown<ActionType>,
    pub config_json: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionUpdateInput {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r#type: Option<OrUnknown<ActionType>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_json: Option<String>,
}

impl SwimlaneRole {
    /// The role a stored value names, or `None`, which means a custom column. The database column is plain
    /// text and has held roles that no longer exist.
    #[must_use]
    pub fn normalize(value: &Value) -> Option<Self> {
        value.as_str()?.parse().ok()
    }

    /// Whether a column with this role never starts an agent by itself, whatever its `auto_spawn` says.
    #[must_use]
    pub const fn never_auto_spawns(self) -> bool {
        match self {
            Self::Todo | Self::Done => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn normalizes_a_role() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "normalize-swimlane-role") {
            case.assert_returns(&SwimlaneRole::normalize(&case.argument(0)));
        }
    }

    #[test]
    fn never_starts_an_agent_in_the_same_columns() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "never-auto-spawn-roles") {
            let roles: Vec<SwimlaneRole> = SwimlaneRole::ALL
                .iter()
                .copied()
                .filter(|role| role.never_auto_spawns())
                .collect();
            case.assert_returns(&roles);
        }
    }
}
