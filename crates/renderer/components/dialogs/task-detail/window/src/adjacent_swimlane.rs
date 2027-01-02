//! The column beside a task's own, for the keys that move it: `adjacent-swimlane.ts`.

use kangentic_shared_types::{OrUnknown, Swimlane, SwimlaneRole};
use kangentic_ui_stores::Shared;
use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColumnStepDirection {
    Left,
    Right,
}

/// The nearest column on that side a task can go to by a key. Never Done, which needs a choice, and never one of
/// another board.
#[must_use]
pub fn adjacent_swimlane<'a>(
    swimlanes: &'a [Shared<Swimlane>],
    current_swimlane_id: &str,
    direction: ColumnStepDirection,
) -> Option<&'a Shared<Swimlane>> {
    let board_id = &swimlanes
        .iter()
        .find(|lane| lane.id == current_swimlane_id)?
        .board_id;
    let on_board = swimlanes.iter().filter(|lane| lane.board_id == *board_id);
    let mut ordered: Vec<_> = on_board.collect();
    ordered.sort_by(|first, second| first.position.get().total_cmp(&second.position.get()));
    let current = ordered
        .iter()
        .position(|lane| lane.id == current_swimlane_id)?;
    let takes_a_task = |lane: &&'a Shared<Swimlane>| {
        lane.role != Some(OrUnknown::Known(SwimlaneRole::Done))
            && !lane.is_archived
            && !lane.is_ghost
    };
    match direction {
        ColumnStepDirection::Left => ordered[..current].iter().copied().rev().find(takes_a_task),
        ColumnStepDirection::Right => ordered[current + 1..].iter().copied().find(takes_a_task),
    }
}
