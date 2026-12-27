//! `kangentic.json`, the board file a team shares.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use crate::json::present;
use crate::{
    ActionConfig, ActionType, AutoCommandMode, Number, OrUnknown, OrValue, PermissionMode, PlanApproval,
    SessionSpawnStrategy, SessionTarget, SwimlaneRole, TextMatchSource,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardColumnConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<OrUnknown<SwimlaneRole>>,
    /// Free-form description of the column's purpose.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub description: Option<Option<String>>,
    /// Null in `kangentic.local.json` clears the team file's icon.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub icon: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_spawn: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archived: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_override: Option<Option<String>>,
    /// Adapter-specific model identifier passed at spawn time (e.g. Claude `--model`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_override: Option<Option<String>>,
    /// Adapter-specific effort/reasoning level passed at spawn time (e.g. Claude `--effort`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort_override: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_context: Option<bool>,
    /// Which session track this column runs a task on (see SessionTarget).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_target: Option<OrUnknown<SessionTarget>>,
    /// What to do with that track on entry (see SessionSpawnStrategy).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_spawn_strategy: Option<OrUnknown<SessionSpawnStrategy>>,
    /// Who approves a plan in this column (see PlanApproval).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_approval: Option<OrUnknown<PlanApproval>>,
    /// How many agents run in this column at once (see `Swimlane.max_agents`).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_agents: Option<Option<Number>>,
    /// What happens when a task enters this column, when its agent finishes a turn here, and when
    /// the task leaves.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automations: Option<BoardColumnAutomations>,
    /// Name of the target column. Null in `kangentic.local.json` clears the team file's.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan_exit_target: Option<Option<String>>,
    /// LEGACY. The column's message to its agent, before automations existed. Read on apply and
    /// converted into a `send_message` automation on the column's On enter group, and never written
    /// any more.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_command: Option<Option<String>>,
    /// LEGACY companion to `autoCommand`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_command_mode: Option<OrUnknown<AutoCommandMode>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BoardTextMatch {
    Text(String),
    List(Vec<String>),
    BoardTextMatchCondition(BoardTextMatchCondition),
}

/// A `kangentic.json` row's Condition, as written: a Text match, an Agent evaluation, or both
/// (format version 2), and every kind written must hold.
///
/// It refuses a key it does not know, because the row would run with a weaker Condition than the file gave
/// it. [`BoardAutomationConfig::condition`] keeps such a one as it was read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum BoardAutomationCondition {
    Text {
        text: BoardTextMatch,
        #[serde(skip_serializing_if = "Option::is_none")]
        agent: Option<String>,
    },
    Agent {
        agent: String,
    },
}

/// A `kangentic.json` row's Task lines (format version 2): priority level NAMES and labels.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardAutomationFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priorities: Option<BoardFilterList>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub labels: Option<BoardFilterList>,
}

/// One kind of a written filter: a bare list is With.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardFilterListObject {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub without: Option<Vec<String>>,
}

/// One kind of a written filter: a bare list is With.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BoardFilterList {
    List(Vec<String>),
    BoardFilterListObject(BoardFilterListObject),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BoardTextPatterns {
    Text(String),
    List(Vec<String>),
}

/// The long form of a `condition.text`: whose message it reads, and its patterns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardTextMatchCondition {
    pub from: OrUnknown<TextMatchSource>,
    pub patterns: BoardTextPatterns,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BoardAutomationConfigCondition {
    Text(String),
    BoardAutomationCondition(BoardAutomationCondition),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardAutomationConfig {
    pub name: String,
    pub r#type: String,
    /// Omitted means enabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The Condition's Task lines: priority level names and labels, each list matching any of its
    /// values (format version 2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<OrValue<BoardAutomationFilter>>,
    /// When the row runs, one kind of two, the way the Edit automation dialog's Condition card
    /// holds one: `{ "agent": "..." }`, prose the Automation agent judges, or `{ "text": "..." |
    /// ["...", ...] }`, a Text match checked in code against the last line the agent writes when
    /// its turn ends (one pattern per item, `*` a wildcard, a leading `!` meaning not; `onTurnEnd`
    /// rows only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<OrValue<BoardAutomationConfigCondition>>,
    /// The most times the row may run on one task, across visits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<Number>,
    /// The Text match key older builds wrote, read only: one pattern, a leading `!` ignored as it
    /// was then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_line: Option<String>,
    /// Every other key the object holds.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// A column's built-in "Send first message" row in kangentic.json (format 3).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BoardFirstMessageConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// The row's Condition Task lines, as a row's `filter` writes them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<OrValue<BoardAutomationFilter>>,
    /// The row's Condition Agent evaluation, as a row writes an Evaluation-only Condition.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardColumnAutomations {
    /// The built-in row a task's first agent in the column opens on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_message: Option<BoardFirstMessageConfig>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_enter: Option<Vec<OrValue<BoardAutomationConfig>>>,
    /// Each time the agent working in the column finishes a turn there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_turn_end: Option<Vec<OrValue<BoardAutomationConfig>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_exit: Option<Vec<OrValue<BoardAutomationConfig>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardActionConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub r#type: OrUnknown<ActionType>,
    pub config: ActionConfig,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardTransitionConfig {
    pub from: String,
    pub to: String,
    pub actions: Vec<String>,
}

/// A command the task window's header and menu run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShortcutConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub command: String,
}

/// One column's strategy delta inside a Board Profile.
///
/// It is written with its keys in the order they were read in, because the board manager compares the texts of two
/// profiles. One that was put together here has them in the order of the fields. For the same reason two entries are equal
/// when they are written as the same text: a change that is taken back can leave another order, and that one is saved.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", remote = "Self")]
pub struct BoardProfileEntry {
    /// Name of the target column (NOT a uuid), matching `BoardColumnConfig.planExitTarget`.
    /// First, since the board manager puts what it does not edit before the rest.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_exit_target: Option<String>,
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
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_command: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_command_mode: Option<OrUnknown<AutoCommandMode>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_spawn: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handoff_context: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_target: Option<OrUnknown<SessionTarget>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_spawn_strategy: Option<OrUnknown<SessionSpawnStrategy>>,
    /// The order of the keys it was read with.
    #[serde(skip)]
    pub key_order: KeyOrder,
}

impl Serialize for BoardProfileEntry {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.key_order.is_empty() {
            return Self::serialize(self, serializer);
        }
        let members = Self::serialize(self, serde_json::value::Serializer);
        self.key_order.write(members, serializer)
    }
}

impl PartialEq for BoardProfileEntry {
    fn eq(&self, other: &Self) -> bool {
        let text = |entry: &Self| serde_json::to_string(entry).ok();
        text(self) == text(other)
    }
}

impl<'de> Deserialize<'de> for BoardProfileEntry {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let members = Map::deserialize(deserializer)?;
        let key_order = KeyOrder::of(&members);
        let entry = Self::deserialize(Value::Object(members)).map_err(serde::de::Error::custom)?;
        Ok(Self { key_order, ..entry })
    }
}

/// The keys of an object in the order they were read in. Two objects with the same values are equal whatever it is.
#[derive(Debug, Clone, Default)]
pub struct KeyOrder(Vec<String>);

impl KeyOrder {
    pub(crate) fn of(members: &Map<String, Value>) -> Self {
        Self(members.keys().cloned().collect())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Writes the members in this order, and behind them the ones that came later.
    pub(crate) fn write<S: Serializer>(
        &self,
        members: serde_json::Result<Value>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let mut members = members.map_err(serde::ser::Error::custom)?;
        let mut ordered = Map::new();
        if let Some(members) = members.as_object_mut() {
            for key in &self.0 {
                ordered.extend(members.shift_remove_entry(key));
            }
            ordered.append(members);
        }
        ordered.serialize(serializer)
    }
}

impl PartialEq for KeyOrder {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// A named alternate ladder of per-column STRATEGY settings, so a task can ride different
/// horsepower per column (e.g. Planning in Opus xhigh, Executing in Opus high, Merge in Sonnet
/// high) without changing the shared board for everyone else.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardProfile {
    /// UUID, assigned on write-back (mirrors `ShortcutConfig.id`).
    pub id: String,
    /// Unique display name.
    pub name: String,
    /// Per-column deltas, keyed by swimlane uuid.
    pub columns: IndexMap<String, BoardProfileEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A board file.
///
/// People edit it by hand, so a row that does not fit its type is kept as it was read ([`OrValue`]), and
/// the rest of the file still loads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardConfig {
    pub version: Number,
    pub columns: Vec<OrValue<BoardColumnConfig>>,
    /// LEGACY, read-only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<OrValue<BoardActionConfig>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transitions: Option<Vec<OrValue<BoardTransitionConfig>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shortcuts: Option<Vec<OrValue<ShortcutConfig>>>,
    /// Saved prompts: the user's own, and starters holding only what differs from the shipped ones
    /// (`src/shared/board/board-prompts.ts`).
    ///
    /// Raw JSON: `normalizeBoardPromptEntries` takes whatever the file holds, an object or an entry with no
    /// `id` included, and makes the [`BoardPromptEntry`](crate::BoardPromptEntry) list. The export copies the
    /// value back as written.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompts: Option<Value>,
    /// Named alternate strategy ladders (see BoardProfile).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profiles: Option<Vec<OrValue<BoardProfile>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_base_branch: Option<String>,
    /// The project's Stop script: a shell command Kangentic runs in a task's folder after an idle
    /// pause, and before a terminal transition's reap, when the task left something running
    /// (`src/main/stop-script/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_script: Option<String>,
    /// How to serve the app from a task's worktree, for its Design agent to capture
    /// (`src/main/design-serve/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serve: Option<BoardServeConfig>,
    #[serde(rename = "_modifiedBy", skip_serializing_if = "Option::is_none")]
    pub modified_by: Option<String>,
}

/// A project's serve command (`BoardConfig.serve`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoardServeConfig {
    /// A shell command run in the task's worktree; `{{port}}` is the reserved port.
    pub command: String,
    /// The page the Browser pane opens once the port listens; `{{port}}` is the same port.
    pub url: String,
}
