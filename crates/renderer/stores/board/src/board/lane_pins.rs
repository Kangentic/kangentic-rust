//! Keeps a moved card in its new column while lists read before the move still arrive.

use std::collections::HashMap;

use indexmap::IndexMap;
use kangentic_shared_types::Task;
use serde::{Deserialize, Serialize};

use super::state::BoardState;
use super::structural_sharing::share_tasks;
use crate::Shared;

/// The column a card shows in, and the row it had before the move.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanePin {
    pub lane_id: String,
    pub from_lane_id: String,
    pub from_updated_at: String,
}

/// The pins a fresh list does not settle: those whose task the list still has as it was before the move.
#[must_use]
pub fn reconcile_lane_pins(
    pins: &Shared<IndexMap<String, LanePin>>,
    payload: &[Shared<Task>],
) -> Shared<IndexMap<String, LanePin>> {
    if pins.is_empty() {
        return pins.clone();
    }
    let by_id: HashMap<&str, &Shared<Task>> = payload
        .iter()
        .map(|task| (task.id.as_str(), task))
        .collect();
    let still_before_the_move = |task_id: &String, pin: &LanePin| {
        by_id.get(task_id.as_str()).is_some_and(|row| {
            row.swimlane_id == pin.from_lane_id && row.updated_at == pin.from_updated_at
        })
    };
    if pins
        .iter()
        .all(|(task_id, pin)| still_before_the_move(task_id, pin))
    {
        return pins.clone();
    }
    pins.with(|pins| pins.retain(|task_id, pin| still_before_the_move(task_id, pin)))
}

impl BoardState {
    /// Takes in a list of tasks from the database.
    pub fn apply_task_list(&mut self, next: Vec<Shared<Task>>) {
        self.lane_pins = reconcile_lane_pins(&self.lane_pins, &next);
        self.tasks = Shared::new(share_tasks(&self.tasks, next));
    }

    pub fn pin_task_lane(&mut self, task_id: &str, pin: LanePin) {
        self.lane_pins.change(|pins| {
            pins.insert(task_id.to_owned(), pin);
        });
    }

    /// Drops the pin when it still points at `expected_lane_id`. A later move has a pin of its own.
    pub fn drop_task_lane_pin(&mut self, task_id: &str, expected_lane_id: &str) {
        let points_there = self
            .lane_pins
            .get(task_id)
            .is_some_and(|pin| pin.lane_id == expected_lane_id);
        if points_there {
            self.lane_pins.change(|pins| {
                pins.shift_remove(task_id);
            });
        }
    }

    pub fn clear_lane_pins(&mut self) {
        if !self.lane_pins.is_empty() {
            self.lane_pins = Shared::default();
        }
    }
}
