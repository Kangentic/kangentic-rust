//! Which steps of the first tour a project has done.

use std::cmp::Ordering;
use std::collections::HashSet;

use kangentic_shared_types::{
    OnboardingBaseline, OnboardingStepKey, OrUnknown, PermissionMode, Swimlane, Task,
};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::Shared;
use serde::{Deserialize, Serialize};

use crate::frame::use_frame;

#[expect(
    clippy::struct_excessive_bools,
    reason = "one for each step, as the checklist shows them"
)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingProgress {
    pub defaults_chosen: bool,
    pub board_shaped: bool,
    pub task_created: bool,
    pub dragged_to_auto_spawn_lane: bool,
    pub task_detail_opened: bool,
    pub done_count: usize,
    pub complete: bool,
}

/// What a project's agents start with.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingDefaults {
    pub default_agent: String,
    pub default_model: Option<String>,
    pub default_effort: Option<String>,
    pub permission_mode: OrUnknown<PermissionMode>,
}

pub const ONBOARDING_STEP_COUNT: usize = 5;
const FIELD_SEPARATOR: &str = "\u{1f}";
const LANE_SEPARATOR: &str = "\u{1e}";

fn by_position(first: &&Shared<Swimlane>, second: &&Shared<Swimlane>) -> Ordering {
    let positions = first.position.get().partial_cmp(&second.position.get());
    positions.unwrap_or(Ordering::Equal)
}

fn shown_lanes(swimlanes: &[Shared<Swimlane>]) -> Vec<&Shared<Swimlane>> {
    let is_shown = |lane: &&Shared<Swimlane>| !lane.is_ghost && !lane.is_archived;
    let mut lanes: Vec<_> = swimlanes.iter().filter(is_shown).collect();
    lanes.sort_by(by_position);
    lanes
}

/// A text that is another one as soon as the person changed a column.
#[must_use]
pub fn build_swimlane_signature(swimlanes: &[Shared<Swimlane>]) -> String {
    fn or_empty(value: Option<&String>) -> &str {
        value.map_or("", String::as_str)
    }
    let lanes = shown_lanes(swimlanes).into_iter().map(|lane| {
        [
            lane.id.as_str(),
            &lane.name,
            &lane.color,
            or_empty(lane.icon.as_ref()),
            or_empty(lane.description.as_ref()),
            if lane.auto_spawn { "1" } else { "0" },
            or_empty(lane.auto_command.as_ref()),
            lane.permission_mode.as_ref().map_or("", OrUnknown::as_str),
            or_empty(lane.agent_override.as_ref()),
            or_empty(lane.model_override.as_ref()),
            or_empty(lane.effort_override.as_ref()),
        ]
        .join(FIELD_SEPARATOR)
    });
    lanes.collect::<Vec<_>>().join(LANE_SEPARATOR)
}

/// The column the tour has the person drag a card to: the first that starts an agent in plan mode, or else the
/// first that starts one.
#[must_use]
pub fn resolve_auto_spawn_lane(swimlanes: &[Shared<Swimlane>]) -> Option<Shared<Swimlane>> {
    let mut candidates = shown_lanes(swimlanes);
    candidates.retain(|lane| lane.auto_spawn);
    let plans = |lane: &&&Shared<Swimlane>| {
        lane.permission_mode == Some(OrUnknown::Known(PermissionMode::Plan))
    };
    let lane = candidates.iter().find(plans).or_else(|| candidates.first());
    lane.map(|lane| (*lane).clone())
}

/// Whether a task stands in a column that starts an agent, hidden columns included.
#[must_use]
pub fn has_task_in_auto_spawn_lane(tasks: &[Shared<Task>], swimlanes: &[Shared<Swimlane>]) -> bool {
    let starts_agents = swimlanes.iter().filter(|lane| lane.auto_spawn);
    let lane_ids: HashSet<&str> = starts_agents.map(|lane| lane.id.as_str()).collect();
    tasks
        .iter()
        .any(|task| lane_ids.contains(task.swimlane_id.as_str()))
}

/// What the steps are told by. `baseline` is how the project was when the tour began.
#[must_use]
pub fn derive_onboarding_progress(
    tasks: &[Shared<Task>],
    swimlanes: &[Shared<Swimlane>],
    baseline: Option<&OnboardingBaseline>,
    current_defaults: Option<&OnboardingDefaults>,
    completed_steps: &[OnboardingStepKey],
) -> OnboardingProgress {
    let signals = BoardSignals {
        has_swimlanes: !swimlanes.is_empty(),
        swimlane_signature: build_swimlane_signature(swimlanes),
        has_task: !tasks.is_empty(),
        has_task_in_auto_spawn_lane: has_task_in_auto_spawn_lane(tasks, swimlanes),
    };
    signals.progress(baseline, current_defaults, completed_steps)
}

/// What the steps need of the board. A component that keeps this is drawn again only when it changes.
#[derive(Clone, PartialEq)]
struct BoardSignals {
    has_swimlanes: bool,
    swimlane_signature: String,
    has_task: bool,
    has_task_in_auto_spawn_lane: bool,
}

impl BoardSignals {
    fn progress(
        &self,
        baseline: Option<&OnboardingBaseline>,
        defaults: Option<&OnboardingDefaults>,
        completed_steps: &[OnboardingStepKey],
    ) -> OnboardingProgress {
        let is_completed = |step| completed_steps.contains(&step);
        let chose_defaults = baseline.zip(defaults).is_some_and(|(baseline, defaults)| {
            defaults.default_agent != baseline.default_agent
                || defaults.default_model != baseline.default_model
                || defaults.default_effort != baseline.default_effort
                || defaults.permission_mode != baseline.permission_mode
        });
        let changed_board = baseline.is_some_and(|baseline| {
            self.has_swimlanes && self.swimlane_signature != baseline.swimlane_signature
        });
        let steps = [
            is_completed(OnboardingStepKey::DefaultsChosen) || chose_defaults,
            is_completed(OnboardingStepKey::BoardShaped) || changed_board,
            is_completed(OnboardingStepKey::TaskCreated) || self.has_task,
            is_completed(OnboardingStepKey::DraggedToAutoSpawnLane)
                || self.has_task_in_auto_spawn_lane,
            is_completed(OnboardingStepKey::TaskDetailOpened),
        ];
        let done_count = steps.iter().filter(|is_done| **is_done).count();
        let [
            defaults_chosen,
            board_shaped,
            task_created,
            dragged_to_auto_spawn_lane,
            task_detail_opened,
        ] = steps;
        OnboardingProgress {
            defaults_chosen,
            board_shaped,
            task_created,
            dragged_to_auto_spawn_lane,
            task_detail_opened,
            done_count,
            complete: done_count == ONBOARDING_STEP_COUNT,
        }
    }
}

/// How far the open project is.
#[must_use]
pub fn use_onboarding_progress() -> OnboardingProgress {
    let frame = use_frame();
    let signals = use_store(&frame.board, |state| BoardSignals {
        has_swimlanes: !state.swimlanes.is_empty(),
        swimlane_signature: build_swimlane_signature(&state.swimlanes),
        has_task: !state.tasks.is_empty(),
        has_task_in_auto_spawn_lane: has_task_in_auto_spawn_lane(&state.tasks, &state.swimlanes),
    });
    let project = use_store(&frame.projects, |state| state.current_project.clone());
    let project_id = project.as_ref().map(|project| project.id.clone());
    let (permission_mode, baseline, completed_steps) = use_store(&frame.configs, move |state| {
        let id = project_id.as_deref();
        (
            state.config.agent.permission_mode.clone(),
            id.and_then(|id| state.config.onboarding_baseline.as_ref()?.get(id).cloned()),
            id.and_then(|id| state.onboarding_steps_completed.get(id).cloned())
                .unwrap_or_default(),
        )
    });
    let defaults = project.map(|project| OnboardingDefaults {
        default_agent: project.default_agent.clone(),
        default_model: project.default_model.clone(),
        default_effort: project.default_effort.clone(),
        permission_mode,
    });
    signals.progress(baseline.as_ref(), defaults.as_ref(), &completed_steps)
}
