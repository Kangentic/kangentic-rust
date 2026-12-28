//! A column's automations and their runs.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{AutoCommandMode, Is, KeyOrder, Number, OrUnknown, Secret};

string_enum! {
    /// An automation type id.
    pub enum AutomationType {
        SendMessage = "send_message",
        RunScript = "run_script",
        Webhook = "webhook",
        Notify = "notify",
        MoveToColumn = "move_to_column",
        SpawnAgent = "spawn_agent",
    }
}

string_enum! {
    /// When an automation runs, relative to the column that owns it: as a task enters it, each time
    /// the agent working there finishes a turn (`turn_end`, the session manager's `'turn-ended'`),
    /// or as the task leaves.
    pub enum AutomationTrigger {
        Enter = "enter",
        TurnEnd = "turn_end",
        Exit = "exit",
    }
}

string_enum! {
    pub enum AutomationConfigWorkingDir {
        Worktree = "worktree",
        Project = "project",
    }
}

string_enum! {
    pub enum AutomationConfigMethod {
        Get = "GET",
        Post = "POST",
        Put = "PUT",
    }
}

/// An automation's per-type payload. It is written with its keys in the order they were read in, as in the original,
/// where a new notice has its title before its body.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", remote = "Self")]
pub struct AutomationConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub method: Option<OrUnknown<AutomationConfigMethod>>,
    /// webhook payload, and the notification's body.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, Secret>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<OrUnknown<AutoCommandMode>>,
    /// Legacy `send_command` key, read on migration as the message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// Per-automation budget.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_minutes: Option<Number>,
    /// Legacy key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<OrUnknown<AutomationConfigWorkingDir>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The destination column's NAME, as `kangentic.json`'s `planExitTarget` names one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_column: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub non_interactive: Option<bool>,
    /// Every other key the object holds. The original hands them on and saves them again.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
    #[serde(skip)]
    pub key_order: KeyOrder,
}

impl Serialize for AutomationConfig {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.key_order.is_empty() {
            return Self::serialize(self, serializer);
        }
        let members = Self::serialize(self, serde_json::value::Serializer);
        self.key_order.write(members, serializer)
    }
}

impl<'de> Deserialize<'de> for AutomationConfig {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let members = Map::deserialize(deserializer)?;
        let key_order = KeyOrder::of(&members);
        let config = Self::deserialize(Value::Object(members)).map_err(serde::de::Error::custom)?;
        Ok(Self {
            key_order,
            ..config
        })
    }
}

/// One automation on one column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ColumnAutomation {
    pub id: String,
    pub swimlane_id: String,
    pub name: String,
    pub r#type: OrUnknown<AutomationType>,
    pub trigger: OrUnknown<AutomationTrigger>,
    /// 0..n WITHIN (swimlane_id, trigger), so the groups never interleave.
    pub position: Number,
    pub enabled: bool,
    pub config: AutomationConfig,
    /// Prose the Automation agent judges before the row runs ("All tests pass").
    #[serde(deserialize_with = "required")]
    pub condition: Option<String>,
    /// The Condition's other kind, Text match: the line the agent's final message must end on, `*`
    /// a wildcard, checked in code with no agent call
    /// (`src/shared/automations/final-line-match.ts`).
    #[serde(deserialize_with = "required")]
    pub final_line: Option<String>,
    /// Whose message the Text match reads: the agent's last line (`'agent'`, the only kind before
    /// #1078) or the user's messages in the turn, the newest one that matches a pattern deciding
    /// (`'user'`).
    pub text_match_source: OrUnknown<TextMatchSource>,
    /// The Condition's Task lines: the row runs only for a task whose priority is one of
    /// `priorities` and that carries one of `labels`, each list checked only when it is not empty.
    #[serde(deserialize_with = "required")]
    pub filter: Option<AutomationTaskFilter>,
    /// The most times this row may run on one task, counted across every visit to the column since
    /// the owner last moved the task to another column (by hand, or by asking an agent), or it last
    /// left Done (`AutomationRunRepository.countRuns`).
    #[serde(deserialize_with = "required")]
    pub max_runs: Option<Number>,
    pub created_at: String,
    pub updated_at: String,
}

string_enum! {
    /// Whose message a Text match reads.
    pub enum TextMatchSource {
        Agent = "agent",
        User = "user",
    }
}

/// A row's Task lines.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationTaskFilter {
    pub priorities: TaskFilterList<Number>,
    pub labels: TaskFilterList<String>,
}

/// What the renderer sends when saving a column's list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationWriteInput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub r#type: OrUnknown<AutomationType>,
    pub trigger: OrUnknown<AutomationTrigger>,
    pub enabled: bool,
    pub config: AutomationConfig,
    /// See `ColumnAutomation.condition`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub condition: Option<Option<String>>,
    /// See `ColumnAutomation.final_line`.
    #[serde(deserialize_with = "required")]
    pub final_line: Option<String>,
    /// See `ColumnAutomation.text_match_source`.
    pub text_match_source: OrUnknown<TextMatchSource>,
    /// See `ColumnAutomation.filter`.
    #[serde(deserialize_with = "required")]
    pub filter: Option<AutomationTaskFilter>,
    /// See `ColumnAutomation.max_runs`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_runs: Option<Option<Number>>,
}

string_enum! {
    pub enum AutomationRunFailureStatus {
        Failed = "failed",
        Interrupted = "interrupted",
    }
}

/// The rationed interruption when an automation fails or is interrupted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRunFailure {
    pub run_id: String,
    pub automation_id: String,
    pub automation_name: String,
    pub column_name: String,
    pub task_id: String,
    pub task_title: String,
    pub project_id: String,
    pub status: AutomationRunFailureStatus,
    #[serde(deserialize_with = "required")]
    pub detail: Option<String>,
    /// False when Run again is not offered: an On task exit row that talks to the agent, which
    /// `runAutomationAgain` refuses because the task has left the column whose agent it was written
    /// for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run_again_offered: Option<bool>,
}

string_enum! {
    /// Terminal state of one automation execution.
    pub enum AutomationRunStatus {
        Running = "running",
        Succeeded = "succeeded",
        Failed = "failed",
        Skipped = "skipped",
        Interrupted = "interrupted",
    }
}

/// The durable record of one execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AutomationRun {
    pub id: String,
    pub automation_id: String,
    pub automation_name: String,
    pub r#type: OrUnknown<AutomationType>,
    pub task_id: String,
    pub swimlane_id: String,
    pub trigger: OrUnknown<AutomationTrigger>,
    pub status: OrUnknown<AutomationRunStatus>,
    /// The skip reason, the error, or a one-line success ("HTTP 204", "exit 0").
    #[serde(deserialize_with = "required")]
    pub detail: Option<String>,
    pub attempts: Number,
    pub started_at: String,
    #[serde(deserialize_with = "required")]
    pub finished_at: Option<String>,
    /// What the Automation agent answered for the row's Condition: true (met, though a later gate
    /// can still skip the run), false (a skipped run, checked again next time), null when the row
    /// has no Condition, it was never asked, or the check gave no answer.
    #[serde(deserialize_with = "required")]
    pub condition_met: Option<bool>,
    /// The Automation agent's one-line reason for its answer, or null.
    #[serde(deserialize_with = "required")]
    pub condition_reason: Option<String>,
    /// What the row's Text match decided: true (met), false (a skipped run, checked again at the
    /// next turn end), null when the row has no Text match.
    #[serde(deserialize_with = "required")]
    pub final_line_met: Option<bool>,
    /// The line Text match read ("The final line reads ..."), or null.
    #[serde(deserialize_with = "required")]
    pub final_line_reason: Option<String>,
    /// The background call that answered the row's Condition: which agent and model, and what it
    /// cost.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub check: Option<Option<AutomationRunCheck>>,
}

string_enum! {
    /// A headless agent call Kangentic makes on the user's behalf, by what it was for.
    pub enum BackgroundCallJob {
        ConditionCheck = "condition_check",
        WorkflowStep = "workflow_step",
        TaskSummary = "task_summary",
        TaskTitle = "task_title",
        TerminalName = "terminal_name",
        GitDraft = "git_draft",
    }
}

string_enum! {
    /// How a background call's CLI run ended.
    pub enum BackgroundCallOutcome {
        Succeeded = "succeeded",
        Failed = "failed",
        TimedOut = "timed_out",
    }
}

/// The background call that answered a run's Condition, as the run log shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationRunCheck {
    pub call_id: String,
    pub agent: String,
    /// The model the CLI reported answering with, else the one Kangentic asked for, else null (the
    /// agent's own default).
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    /// True when `model` is what the CLI reported rather than what was asked for.
    pub model_reported: bool,
    #[serde(deserialize_with = "required")]
    pub effort: Option<String>,
    /// Token counts and cost are null, never zero, when the agent reports none.
    #[serde(deserialize_with = "required")]
    pub input_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cache_creation_input_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cache_read_input_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub output_tokens: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
    pub duration_ms: Number,
    pub outcome: OrUnknown<BackgroundCallOutcome>,
    /// How many run rows this one call answered.
    pub rows_answered: Number,
}

/// What `IPC.AUTOMATION_RUN_AGAIN` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum AutomationRunAgainResult {
    Ok {
        ok: Is<true>,
        run_id: String,
        automation_name: String,
        column_name: String,
        status: OrUnknown<AutomationRunStatus>,
        #[serde(deserialize_with = "required")]
        detail: Option<String>,
    },
    Failed {
        ok: Is<false>,
        error: String,
    },
}

/// Payload of `IPC.AUTOMATION_RUNS_INTERRUPTED`: the project-open sweep's count of runs a quit left
/// mid-flight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutomationInterruptedSummary {
    pub project_id: String,
    pub count: Number,
}

/// The values a task has to have, and the values it must not have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskFilterList<T> {
    pub with: Vec<T>,
    pub without: Vec<T>,
}

#[cfg(test)]
mod tests {
    use super::AutomationConfig;

    #[test]
    fn a_config_is_written_as_it_was_read() {
        let read = r#"{"title":"Look","body":"It is ready.","fromALaterVersion":{"b":1,"a":2},"url":"https://example.com"}"#;
        let mut config: AutomationConfig = serde_json::from_str(read).unwrap();
        assert_eq!(serde_json::to_string(&config).unwrap(), read);
        // What comes later stands behind the rest, and what is taken away is gone.
        config.url = None;
        config.message = Some("Go on".to_owned());
        let changed = r#"{"title":"Look","body":"It is ready.","fromALaterVersion":{"b":1,"a":2},"message":"Go on"}"#;
        assert_eq!(serde_json::to_string(&config).unwrap(), changed);
    }
}
