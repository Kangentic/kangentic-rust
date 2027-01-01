//! The columns a task goes through, from To Do to Done.

use kangentic_shared_types::{
    WorkflowBoardEnds, WorkflowColumnEnd, WorkflowRouteStep, WorkflowRouteStepState,
    WorkflowTaskPlace,
};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackEnd {
    Todo,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackStopState {
    Done,
    Current,
    Ahead,
}

impl TrackStopState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Current => "current",
            Self::Ahead => "ahead",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackStop {
    pub swimlane_id: String,
    pub name: String,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub end: Option<TrackEnd>,
    pub state: TrackStopState,
}

impl TrackStop {
    fn at_end(column: &WorkflowColumnEnd, end: TrackEnd, state: TrackStopState) -> Self {
        Self {
            swimlane_id: column.swimlane_id.clone(),
            name: column.name.clone(),
            color: column.color.clone(),
            icon: column.icon.clone(),
            end: Some(end),
            state,
        }
    }
}

#[must_use]
pub fn is_at_to_do(place: WorkflowTaskPlace) -> bool {
    matches!(place, WorkflowTaskPlace::Planned | WorkflowTaskPlace::Todo)
}

#[must_use]
pub fn track_stops(
    steps: &[WorkflowRouteStep],
    ends: Option<&WorkflowBoardEnds>,
    place: WorkflowTaskPlace,
) -> Vec<TrackStop> {
    let todo = ends.and_then(|ends| ends.todo.as_ref()).map(|todo| {
        let state = if is_at_to_do(place) {
            TrackStopState::Current
        } else {
            TrackStopState::Done
        };
        TrackStop::at_end(todo, TrackEnd::Todo, state)
    });
    let done = ends.and_then(|ends| ends.done.as_ref()).map(|done| {
        let state = if place == WorkflowTaskPlace::Done {
            TrackStopState::Current
        } else {
            TrackStopState::Ahead
        };
        TrackStop::at_end(done, TrackEnd::Done, state)
    });
    let between = steps.iter().filter_map(|step| {
        let state = match step.state {
            WorkflowRouteStepState::Done => TrackStopState::Done,
            WorkflowRouteStepState::Current => TrackStopState::Current,
            WorkflowRouteStepState::Ahead => TrackStopState::Ahead,
            WorkflowRouteStepState::Skipped => return None,
        };
        Some(TrackStop {
            swimlane_id: step.swimlane_id.clone(),
            name: step.name.clone(),
            color: step.color.clone(),
            icon: step.icon.clone(),
            end: None,
            state,
        })
    });
    todo.into_iter().chain(between).chain(done).collect()
}
