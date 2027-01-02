//! The helpers `BoardManagerDialog.tsx` exports: the columns and the profiles while the board manager edits them, and
//! what a save sends.
//!
//! Left out: `hasOverride`, which always answers no and which nothing calls.

use std::ops::Deref;

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_content::automations::filter::normalize_task_filter;
use kangentic_shared_content::automations::first_message::{
    normalize_first_message, normalize_first_message_condition,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::templates::DEFAULT_SPAWN_PROMPT_TEMPLATE;
use kangentic_shared_types::{
    AutoCommandMode, BoardProfile, BoardProfileEntry, KeyOrder, Number, PermissionMode,
    PlanApproval, SessionSpawnStrategy, SessionTarget, Swimlane, SwimlaneCreateInput, SwimlaneRole,
    SwimlaneUpdateInput,
};
use kangentic_ui_common::column_picker::ColumnPickerChoice;
use serde::{Deserialize, Serialize};

use crate::automation::automation_drafts::{is_new_id, new_draft_id};

/// The color of a new column.
pub const DEFAULT_COLOR: &str = "#3b82f6";

/// Columns by their id, in the order they came.
pub type Columns = IndexMap<String, Swimlane>;

/// Whether a column is not saved yet.
#[must_use]
pub fn is_new_draft_id(id: &str) -> bool {
    is_new_id(id)
}

/// What of a column a profile can set. The names are those of [`BoardProfileEntry`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProfileField {
    AgentOverride,
    ModelOverride,
    EffortOverride,
    PermissionMode,
    AutoCommand,
    AutoCommandMode,
    AutoSpawn,
    HandoffContext,
    SessionTarget,
    SessionSpawnStrategy,
}

impl ProfileField {
    /// A stored `null` counts: the profile takes the column's value away with it.
    const fn is_in(self, entry: &BoardProfileEntry) -> bool {
        match self {
            Self::AgentOverride => entry.agent_override.is_some(),
            Self::ModelOverride => entry.model_override.is_some(),
            Self::EffortOverride => entry.effort_override.is_some(),
            Self::PermissionMode => entry.permission_mode.is_some(),
            Self::AutoCommand => entry.auto_command.is_some(),
            Self::AutoCommandMode => entry.auto_command_mode.is_some(),
            Self::AutoSpawn => entry.auto_spawn.is_some(),
            Self::HandoffContext => entry.handoff_context.is_some(),
            Self::SessionTarget => entry.session_target.is_some(),
            Self::SessionSpawnStrategy => entry.session_spawn_strategy.is_some(),
        }
    }
}

fn is_role(lane: &Swimlane, role: SwimlaneRole) -> bool {
    lane.role.as_ref().is_some_and(|own| *own == role)
}

/// The columns a task can go to when its plan is approved, the column itself among them. The one that is picked stays
/// in the list whatever it is.
#[must_use]
pub fn plan_exit_choices(
    lane_order: &[String],
    drafts: &Columns,
    column: &Swimlane,
    new_draft_ids: &IndexSet<String>,
) -> Vec<ColumnPickerChoice> {
    let lanes = lane_order.iter().filter_map(|id| drafts.get(id));
    lanes
        .filter(|lane| {
            lane.id == column.id
                || Some(&lane.id) == column.plan_exit_target_id.as_ref()
                || (!is_role(lane, SwimlaneRole::Todo)
                    && !is_role(lane, SwimlaneRole::Done)
                    && !new_draft_ids.contains(&lane.id))
        })
        .map(|lane| ColumnPickerChoice {
            value: lane.id.clone(),
            name: lane.name.clone(),
            color: Some(lane.color.clone()),
            icon: lane.into(),
        })
        .collect()
}

/// The column as it is under a profile.
#[must_use]
pub fn fold_profile_over_draft(base: &Swimlane, profile: Option<&BoardProfile>) -> Swimlane {
    let mut folded = base.clone();
    let Some(entry) = profile.and_then(|profile| profile.columns.get(&base.id)) else {
        return folded;
    };
    let entry = entry.clone();
    let lay = |own: &mut Option<String>, set: Option<Option<String>>| {
        if let Some(value) = set {
            *own = value;
        }
    };
    lay(&mut folded.agent_override, entry.agent_override);
    lay(&mut folded.model_override, entry.model_override);
    lay(&mut folded.effort_override, entry.effort_override);
    lay(&mut folded.auto_command, entry.auto_command);
    if let Some(mode) = entry.permission_mode {
        folded.permission_mode = mode;
    }
    if let Some(mode) = entry.auto_command_mode {
        folded.auto_command_mode = mode;
    }
    if let Some(is_on) = entry.auto_spawn {
        folded.auto_spawn = is_on;
    }
    if let Some(is_on) = entry.handoff_context {
        folded.handoff_context = is_on;
    }
    if let Some(target) = entry.session_target {
        folded.session_target = target;
    }
    if let Some(strategy) = entry.session_spawn_strategy {
        folded.session_spawn_strategy = strategy;
    }
    folded
}

#[must_use]
pub fn profile_sets_field(
    profile: Option<&BoardProfile>,
    column_id: &str,
    field: ProfileField,
) -> bool {
    let entry = profile.and_then(|profile| profile.columns.get(column_id));
    entry.is_some_and(|entry| field.is_in(entry))
}

/// Whether a value of the overview stands in a chip: the profile sets it, or with no profile the column does.
#[must_use]
pub fn overview_value_changed(
    profile: Option<&BoardProfile>,
    column_id: &str,
    field: ProfileField,
    column_pins: bool,
) -> bool {
    match profile {
        Some(_) => profile_sets_field(profile, column_id, field),
        None => column_pins,
    }
}

/// What a profile has to store so that `base` reads as `edited` under it. What is equal is left out, so it goes on
/// following the column.
#[must_use]
pub fn diff_strategy_against_base(edited: &Swimlane, base: &Swimlane) -> BoardProfileEntry {
    fn changed<Value: PartialEq + Clone>(edited: &Value, base: &Value) -> Option<Value> {
        (edited != base).then(|| edited.clone())
    }
    BoardProfileEntry {
        agent_override: changed(&edited.agent_override, &base.agent_override),
        model_override: changed(&edited.model_override, &base.model_override),
        effort_override: changed(&edited.effort_override, &base.effort_override),
        permission_mode: changed(&edited.permission_mode, &base.permission_mode),
        auto_command: changed(&edited.auto_command, &base.auto_command),
        auto_command_mode: changed(&edited.auto_command_mode, &base.auto_command_mode),
        auto_spawn: changed(&edited.auto_spawn, &base.auto_spawn),
        handoff_context: changed(&edited.handoff_context, &base.handoff_context),
        session_target: changed(&edited.session_target, &base.session_target),
        session_spawn_strategy: changed(
            &edited.session_spawn_strategy,
            &base.session_spawn_strategy,
        ),
        plan_exit_target: None,
        key_order: KeyOrder::default(),
    }
}

/// What an entry holds that the dialog does not edit, and so has to keep.
#[must_use]
pub fn carry_unmapped_entry_keys(existing: Option<&BoardProfileEntry>) -> BoardProfileEntry {
    BoardProfileEntry {
        plan_exit_target: existing.and_then(|entry| entry.plan_exit_target.clone()),
        ..BoardProfileEntry::default()
    }
}

/// A column with no original is new.
#[must_use]
pub fn is_dirty(draft: &Swimlane, original: Option<&Swimlane>) -> bool {
    original != Some(draft)
}

fn by_position<'lanes>(
    lanes: impl Iterator<Item = &'lanes Swimlane>,
    pending_delete_ids: &IndexSet<String>,
) -> Vec<String> {
    let mut lanes: Vec<&Swimlane> = lanes
        .filter(|lane| !pending_delete_ids.contains(&lane.id))
        .collect();
    lanes.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
    lanes.into_iter().map(|lane| lane.id.clone()).collect()
}

/// The order of the columns in the dialog once the store has other ones.
///
/// With no reorder of its own the dialog takes the store's order, with its new columns before Done. After a reorder it
/// keeps its own: ids that went are dropped, and ids it never saw go before Done. A column that waits to be deleted is
/// still in the store, and stays out.
#[must_use]
pub fn reconcile_lane_order<Lane: Deref<Target = Swimlane>>(
    previous_order: &[String],
    swimlanes: &[Lane],
    has_local_reorder: bool,
    pending_delete_ids: &IndexSet<String>,
) -> Vec<String> {
    let sorted = by_position(swimlanes.iter().map(Deref::deref), pending_delete_ids);
    let before_done = |order: &[String]| {
        let is_done = |id: &String| {
            let lane = swimlanes.iter().find(|lane| lane.id == *id);
            lane.is_some_and(|lane| is_role(lane, SwimlaneRole::Done))
        };
        order.iter().position(is_done).unwrap_or(order.len())
    };
    let (mut order, added) = if has_local_reorder {
        let kept: Vec<String> = previous_order
            .iter()
            .filter(|id| is_new_id(id) || sorted.contains(id))
            .cloned()
            .collect();
        let incoming: Vec<String> = sorted.into_iter().filter(|id| !kept.contains(id)).collect();
        (kept, incoming)
    } else {
        let new_ids = previous_order.iter().filter(|id| is_new_id(id));
        let missing: Vec<String> = new_ids.filter(|id| !sorted.contains(id)).cloned().collect();
        (sorted, missing)
    };
    let at = before_done(&order);
    order.splice(at..at, added);
    order
}

/// The saved columns that stand somewhere else than in the store. None while the two have not the same columns.
#[must_use]
pub fn reordered_column_ids(
    lane_order: &[String],
    originals: &Columns,
    pending_delete_ids: &IndexSet<String>,
) -> IndexSet<String> {
    let persisted: Vec<&String> = lane_order.iter().filter(|id| !is_new_id(id)).collect();
    let original = by_position(originals.values(), pending_delete_ids);
    if persisted.len() != original.len() {
        return IndexSet::new();
    }
    let moved = persisted.into_iter().zip(&original);
    moved
        .filter(|(id, original)| id != original)
        .map(|(id, _)| id.clone())
        .collect()
}

#[must_use]
pub fn is_order_changed(
    lane_order: &[String],
    originals: &Columns,
    pending_delete_ids: &IndexSet<String>,
) -> bool {
    !reordered_column_ids(lane_order, originals, pending_delete_ids).is_empty()
}

fn trimmed(text: Option<&String>) -> Option<String> {
    let text = text.map(|text| js::trim(text));
    text.filter(|text| !text.is_empty()).map(str::to_owned)
}

fn filled(text: Option<&String>) -> Option<String> {
    text.filter(|text| !text.is_empty()).cloned()
}

fn is_plan_mode(draft: &Swimlane) -> bool {
    draft
        .permission_mode
        .as_ref()
        .is_some_and(|mode| *mode == PermissionMode::Plan)
}

/// What a save sends of a column that is there. The settings of agents are left out for To Do and Done, and those of
/// plans for a column that does not run in plan mode.
#[must_use]
pub fn build_update_input(draft: &Swimlane, original: &Swimlane) -> SwimlaneUpdateInput {
    let create = build_create_input(draft);
    let runs_agents =
        !is_role(original, SwimlaneRole::Todo) && !is_role(original, SwimlaneRole::Done);
    SwimlaneUpdateInput {
        id: draft.id.clone(),
        name: Some(create.name),
        description: create.description,
        color: create.color,
        icon: create.icon,
        position: None,
        is_archived: None,
        is_ghost: None,
        permission_mode: create.permission_mode.filter(|_| runs_agents),
        auto_spawn: create.auto_spawn.filter(|_| runs_agents),
        auto_command: create.auto_command.filter(|_| runs_agents),
        auto_command_mode: create.auto_command_mode.filter(|_| runs_agents),
        first_message_enabled: create.first_message_enabled.filter(|_| runs_agents),
        first_message: create.first_message.filter(|_| runs_agents),
        first_message_filter: create.first_message_filter.filter(|_| runs_agents),
        first_message_condition: create.first_message_condition.filter(|_| runs_agents),
        plan_exit_target_id: create.plan_exit_target_id,
        plan_approval: create.plan_approval,
        agent_override: create.agent_override.filter(|_| runs_agents),
        model_override: create.model_override.filter(|_| runs_agents),
        effort_override: create.effort_override.filter(|_| runs_agents),
        handoff_context: create.handoff_context.filter(|_| runs_agents),
        session_target: create.session_target.filter(|_| runs_agents),
        session_spawn_strategy: create.session_spawn_strategy.filter(|_| runs_agents),
        max_agents: create.max_agents.filter(|_| runs_agents),
    }
}

#[must_use]
pub fn build_create_input(draft: &Swimlane) -> SwimlaneCreateInput {
    let first_message = normalize_first_message(
        draft.first_message.as_deref(),
        DEFAULT_SPAWN_PROMPT_TEMPLATE,
    );
    let condition = normalize_first_message_condition(draft.first_message_condition.as_deref());
    let is_plan_mode = is_plan_mode(draft);
    SwimlaneCreateInput {
        board_id: Some(draft.board_id.clone()).filter(|id| !id.is_empty()),
        name: js::trim(&draft.name).to_owned(),
        description: Some(trimmed(draft.description.as_ref())),
        color: Some(draft.color.clone()),
        icon: Some(draft.icon.clone()),
        permission_mode: Some(draft.permission_mode.clone()),
        auto_spawn: Some(draft.auto_spawn),
        auto_command: Some(trimmed(draft.auto_command.as_ref())),
        auto_command_mode: Some(draft.auto_command_mode.clone()),
        first_message_enabled: Some(draft.first_message_enabled),
        first_message: Some(first_message.map(str::to_owned)),
        first_message_filter: Some(normalize_task_filter(draft.first_message_filter.as_ref())),
        first_message_condition: Some(condition.map(str::to_owned)),
        plan_exit_target_id: is_plan_mode.then(|| filled(draft.plan_exit_target_id.as_ref())),
        plan_approval: is_plan_mode.then(|| draft.plan_approval.clone()),
        agent_override: Some(filled(draft.agent_override.as_ref())),
        model_override: Some(trimmed(draft.model_override.as_ref())),
        effort_override: Some(filled(draft.effort_override.as_ref())),
        handoff_context: Some(draft.handoff_context),
        session_target: Some(draft.session_target.clone()),
        session_spawn_strategy: Some(draft.session_spawn_strategy.clone()),
        max_agents: Some(draft.max_agents),
        is_archived: None,
    }
}

/// A column that is not saved yet. Its name is saved with the board, so it is English in every language.
#[must_use]
pub fn make_new_draft(board_id: String, created_at: String) -> Swimlane {
    Swimlane {
        id: new_draft_id(),
        board_id,
        name: "New column".to_owned(),
        description: None,
        role: None,
        position: Number::ZERO,
        color: DEFAULT_COLOR.to_owned(),
        icon: None,
        is_archived: false,
        is_ghost: false,
        permission_mode: None,
        auto_spawn: false,
        auto_command: Some(String::new()),
        auto_command_mode: AutoCommandMode::Immediate.into(),
        first_message_enabled: true,
        first_message: None,
        first_message_filter: None,
        first_message_condition: None,
        plan_exit_target_id: None,
        plan_approval: PlanApproval::Manual.into(),
        agent_override: None,
        model_override: None,
        effort_override: None,
        handoff_context: false,
        session_target: SessionTarget::Main.into(),
        session_spawn_strategy: SessionSpawnStrategy::CreateOrResume.into(),
        max_agents: None,
        created_at,
    }
}
