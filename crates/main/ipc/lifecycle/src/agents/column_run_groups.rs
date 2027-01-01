//! `column-run-groups.ts`: which cards of a column with an agent limit are at work, and which are in line.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use kangentic_shared_domain::sessions::{
    RunGroup, RunOrderTask, sort_by_run_order, sorts_by_run_order,
};
use kangentic_shared_types::{Number, Swimlane, Task};
use kangentic_transition_engine::spawn::spawn_progress::SpawnProgress;

use crate::app::ColumnSlots;

/// Which part of its column each task of a project is in, as it was when it was read.
#[derive(Debug, Clone, Default)]
pub struct RunGroups {
    holding: HashSet<String>,
    in_line: HashSet<String>,
    /// By task, what its card shows while its agent starts.
    starting: IndexMap<String, String>,
}

impl RunGroups {
    /// `readRunGroups`
    #[must_use]
    pub fn read(slots: &dyn ColumnSlots, progress: &SpawnProgress, project_id: &str) -> Self {
        let holders = slots.holders().into_iter();
        Self {
            holding: holders
                .filter(|holder| holder.project_id == project_id)
                .map(|holder| holder.task_id)
                .collect(),
            in_line: slots.claims(project_id),
            starting: progress.in_flight(),
        }
    }

    #[must_use]
    pub fn of(&self, task_id: &str) -> RunGroup {
        if self.holding.contains(task_id) {
            RunGroup::Holding
        } else if self.in_line.contains(task_id) || self.starting.contains_key(task_id) {
            RunGroup::InLine
        } else {
            RunGroup::Parked
        }
    }
}

/// A card on a board.
pub trait BoardCard: RunOrderTask {
    fn swimlane_id(&self) -> &str;

    fn put_at(&mut self, position: Number);
}

impl BoardCard for Task {
    fn swimlane_id(&self) -> &str {
        &self.swimlane_id
    }

    fn put_at(&mut self, position: Number) {
        self.position = position;
    }
}

/// `positionsInRunOrder`: the cards, with those of a column with a limit numbered as it shows them. `read_groups`
/// is asked only when a column has one.
#[must_use]
pub fn positions_in_run_order<Card: BoardCard>(
    mut cards: Vec<Card>,
    columns: &[Swimlane],
    read_groups: impl FnOnce() -> RunGroups,
) -> Vec<Card> {
    let limited = columns
        .iter()
        .filter(|column| sorts_by_run_order(column.max_agents));
    let limited: HashSet<&str> = limited.map(|column| column.id.as_str()).collect();
    if limited.is_empty() {
        return cards;
    }
    let groups = read_groups();
    let mut places: HashMap<String, Number> = HashMap::new();
    for column_id in limited {
        let in_column = cards.iter().filter(|card| card.swimlane_id() == column_id);
        let in_order = sort_by_run_order(in_column, |task_id| groups.of(task_id));
        let numbered = in_order.into_iter().zip(0_u32..);
        places.extend(numbered.map(|(card, place)| (card.id().to_owned(), Number::from(place))));
    }
    for card in &mut cards {
        if let Some(place) = places.get(card.id()) {
            card.put_at(*place);
        }
    }
    cards
}
