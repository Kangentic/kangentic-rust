//! What a column asks for, with the task's profile laid over it.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::{LazyLock, Mutex, PoisonError};

use kangentic_shared_domain::js::trim;
use kangentic_shared_domain::project_boards::columns_on_same_board;
use kangentic_shared_types::{
    AutoCommandMode, AutomationTrigger, AutomationType, BoardProfile, ColumnAutomation, OrUnknown,
    SessionSpawnStrategy, SessionTarget, Swimlane, SwimlaneRole, Task,
};
use serde::Serialize;

use crate::{StoredMode, short};

/// The settings a profile can change in a column.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ColumnStrategy {
    pub agent_override: Option<String>,
    pub model_override: Option<String>,
    pub effort_override: Option<String>,
    pub permission_mode: Option<StoredMode>,
    pub auto_spawn: bool,
    pub handoff_context: bool,
    pub session_target: OrUnknown<SessionTarget>,
    pub session_spawn_strategy: OrUnknown<SessionSpawnStrategy>,
    pub plan_exit_target_id: Option<String>,
}

/// The tasks and profiles already warned about, so a task that spawns often does not fill the log.
static WARNED_DANGLING_PROFILES: LazyLock<Mutex<HashSet<(String, String)>>> =
    LazyLock::new(Mutex::default);

/// The profile a task runs with. `None` for a task on no profile, and for one whose profile is gone, which runs
/// on the columns' own settings.
#[must_use]
pub fn find_task_profile<'a>(
    profiles: &'a [BoardProfile],
    profile_id: Option<&str>,
    task_id: Option<&str>,
) -> Option<&'a BoardProfile> {
    let profile_id = profile_id.filter(|id| !id.is_empty())?;
    let found = profiles.iter().find(|profile| profile.id == profile_id);
    if found.is_none() {
        let key = (
            task_id.unwrap_or("unknown").to_owned(),
            profile_id.to_owned(),
        );
        let is_new = WARNED_DANGLING_PROFILES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key);
        if is_new {
            tracing::warn!(
                "[column-strategy] Task {} references unknown profile {} - falling back to the columns' own \
                 settings. The profile was likely renamed away or deleted by a teammate.",
                task_id.map_or("?", short),
                short(profile_id)
            );
        }
    }
    found
}

/// The column's settings with the profile's entry for it on top. A key the entry has wins even when it holds
/// `null`, which clears the column's setting. `columns` finds the profile's plan target, which it names. They may be
/// those of the whole project, because the name is looked for on the column's own board.
#[must_use]
pub fn resolve_column_strategy(
    lane: Option<&Swimlane>,
    profile: Option<&BoardProfile>,
    columns: Option<&[Swimlane]>,
) -> ColumnStrategy {
    let Some(lane) = lane else {
        return ColumnStrategy {
            agent_override: None,
            model_override: None,
            effort_override: None,
            permission_mode: None,
            auto_spawn: false,
            handoff_context: false,
            session_target: SessionTarget::Main.into(),
            session_spawn_strategy: SessionSpawnStrategy::CreateOrResume.into(),
            plan_exit_target_id: None,
        };
    };
    let base = ColumnStrategy {
        agent_override: lane.agent_override.clone(),
        model_override: lane.model_override.clone(),
        effort_override: lane.effort_override.clone(),
        permission_mode: lane.permission_mode.clone(),
        auto_spawn: lane.auto_spawn,
        handoff_context: lane.handoff_context,
        session_target: lane.session_target.clone(),
        session_spawn_strategy: lane.session_spawn_strategy.clone(),
        plan_exit_target_id: lane.plan_exit_target_id.clone(),
    };
    let Some(entry) = profile.and_then(|profile| profile.columns.get(&lane.id)) else {
        return base;
    };
    ColumnStrategy {
        agent_override: entry.agent_override.clone().unwrap_or(base.agent_override),
        model_override: entry.model_override.clone().unwrap_or(base.model_override),
        effort_override: entry
            .effort_override
            .clone()
            .unwrap_or(base.effort_override),
        permission_mode: entry
            .permission_mode
            .clone()
            .unwrap_or(base.permission_mode),
        auto_spawn: entry.auto_spawn.unwrap_or(base.auto_spawn),
        handoff_context: entry.handoff_context.unwrap_or(base.handoff_context),
        session_target: entry.session_target.clone().unwrap_or(base.session_target),
        session_spawn_strategy: entry
            .session_spawn_strategy
            .clone()
            .unwrap_or(base.session_spawn_strategy),
        plan_exit_target_id: plan_exit_target_id(
            entry.plan_exit_target.as_deref(),
            columns,
            &lane.id,
        )
        .or(base.plan_exit_target_id),
    }
}

/// The column with its settings replaced by [`resolve_column_strategy`]'s.
#[must_use]
pub fn apply_profile_to_lane<'a>(
    lane: Option<&'a Swimlane>,
    profile: Option<&BoardProfile>,
    columns: Option<&[Swimlane]>,
) -> Option<Cow<'a, Swimlane>> {
    let lane = lane?;
    if profile.is_none() {
        return Some(Cow::Borrowed(lane));
    }
    let strategy = resolve_column_strategy(Some(lane), profile, columns);
    Some(Cow::Owned(Swimlane {
        agent_override: strategy.agent_override,
        model_override: strategy.model_override,
        effort_override: strategy.effort_override,
        permission_mode: strategy.permission_mode,
        auto_spawn: strategy.auto_spawn,
        handoff_context: strategy.handoff_context,
        session_target: strategy.session_target,
        session_spawn_strategy: strategy.session_spawn_strategy,
        plan_exit_target_id: strategy.plan_exit_target_id,
        ..lane.clone()
    }))
}

/// Whether a move goes from one column that runs an agent to another.
#[must_use]
pub fn is_move_between_agent_columns(
    from_lane: Option<&Swimlane>,
    to_lane: Option<&Swimlane>,
    profile: Option<&BoardProfile>,
) -> bool {
    let (Some(from_lane), Some(to_lane)) = (from_lane, to_lane) else {
        return false;
    };
    from_lane.id != to_lane.id
        && [from_lane, to_lane].into_iter().all(|lane| {
            !never_auto_spawns(lane.role.as_ref())
                && resolve_column_strategy(Some(lane), profile, None).auto_spawn
        })
}

/// Whether a column of this role runs no agent, whatever its own setting says.
pub(crate) fn never_auto_spawns(role: Option<&OrUnknown<SwimlaneRole>>) -> bool {
    role.and_then(OrUnknown::known)
        .is_some_and(SwimlaneRole::never_auto_spawns)
}

/// The task's own message, else the column's. An empty one counts as set.
#[must_use]
pub fn resolve_effective_auto_command<'a>(
    task_auto_command: Option<&'a str>,
    column_auto_command: Option<&'a str>,
) -> Option<&'a str> {
    task_auto_command.or(column_auto_command)
}

/// What the automation runner knows about the guards on a row.
pub trait RowGuards {
    /// Whether anything can keep the row from running.
    fn has_guard(&self, row: &ColumnAutomation) -> bool;
    /// The same, leaving out the lines that pick the row's tasks.
    fn has_guard_besides_task_lines(&self, row: &ColumnAutomation) -> bool;
    /// Whether the row's lines on priority and labels take this task.
    fn row_matches_task_filter(&self, row: &ColumnAutomation, task: &Task) -> bool;
}

/// The message a column sends an arriving card.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ColumnMessage {
    /// The row that sends it.
    pub id: String,
    pub message: String,
    pub mode: OrUnknown<AutoCommandMode>,
    /// The runner has to decide whether the row runs at all.
    pub guarded: bool,
}

/// The column's first message row that is on. With a task, rows that are not for it are passed over, and those
/// lines no longer count as a guard.
#[must_use]
pub fn resolve_column_message(
    automations: &[ColumnAutomation],
    task: Option<&Task>,
    guards: &(impl RowGuards + ?Sized),
) -> Option<ColumnMessage> {
    let row = automations
        .iter()
        .filter(|row| {
            row.r#type == AutomationType::SendMessage
                && row.trigger == AutomationTrigger::Enter
                && row.enabled
        })
        .filter(|row| task.is_none_or(|task| guards.row_matches_task_filter(row, task)))
        .min_by(|left, right| left.position.get().total_cmp(&right.position.get()))?;
    let written = row
        .config
        .message
        .as_deref()
        .or(row.config.command.as_deref());
    let message = trim(written.unwrap_or_default());
    if message.is_empty() {
        return None;
    }
    let guarded = if task.is_none() {
        guards.has_guard(row)
    } else {
        guards.has_guard_besides_task_lines(row)
    };
    Some(ColumnMessage {
        id: row.id.clone(),
        message: message.to_owned(),
        mode: row
            .config
            .mode
            .clone()
            .unwrap_or_else(|| AutoCommandMode::Immediate.into()),
        guarded,
    })
}

fn plan_exit_target_id(
    target_name: Option<&str>,
    columns: Option<&[Swimlane]>,
    from_column_id: &str,
) -> Option<String> {
    let target_name = target_name.filter(|name| !name.is_empty())?;
    columns_on_same_board(columns?, Some(from_column_id))
        .into_iter()
        .find(|column| column.name == target_name)
        .map(|column| column.id.clone())
}
