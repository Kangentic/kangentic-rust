//! The order of the cards in a column with an agent limit: those at work, those in line, then the rest.

use kangentic_shared_types::{Number, Task};
use serde::{Deserialize, Serialize};

use kangentic_shared_types::text_enum;

text_enum! {
    /// Which part of the column a card is in, first to last.
    #[derive(PartialOrd, Ord)]
    pub enum RunGroup {
        /// Its agent has one of the column's slots.
        Holding = "holding",
        InLine = "inLine",
        Parked = "parked",
    }
}

/// A card that has a place in its column.
pub trait RunOrderTask {
    fn id(&self) -> &str;
    fn position(&self) -> Number;
}

impl RunOrderTask for Task {
    fn id(&self) -> &str {
        &self.id
    }

    fn position(&self) -> Number {
        self.position
    }
}

impl<Card: RunOrderTask> RunOrderTask for &Card {
    fn id(&self) -> &str {
        (*self).id()
    }

    fn position(&self) -> Number {
        (*self).position()
    }
}

/// Whether a column's cards are in this order, which its limit decides.
#[must_use]
pub fn sorts_by_run_order(max_agents: Option<Number>) -> bool {
    max_agents.is_some_and(|limit| limit.get() >= 1.0)
}

#[must_use]
pub fn sort_by_run_order<Card: RunOrderTask>(
    cards: impl IntoIterator<Item = Card>,
    group_of: impl Fn(&str) -> RunGroup,
) -> Vec<Card> {
    let mut keyed: Vec<(RunGroup, f64, Card)> = cards
        .into_iter()
        // Adding 0 makes -0 the same as 0, as it is in JavaScript.
        .map(|card| (group_of(card.id()), card.position().get() + 0.0, card))
        .collect();
    keyed.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.total_cmp(&right.1)));
    keyed.into_iter().map(|(_, _, card)| card).collect()
}

/// Where a card goes, by the card it goes next to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum RunOrderAnchor {
    Before { task_id: String },
    After { task_id: String },
    End,
}

impl RunOrderAnchor {
    fn task_id(&self) -> Option<&str> {
        match self {
            Self::Before { task_id } | Self::After { task_id } => Some(task_id),
            Self::End => None,
        }
    }
}

/// Where a dropped card lands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RunDrop {
    pub slot: usize,
    pub anchor: RunOrderAnchor,
}

/// Where a card dropped at `slot` lands: as near to it as its own group allows. `others` are the column's
/// other cards in run order.
#[must_use]
pub fn run_drop_at<Card: RunOrderTask>(
    others: &[Card],
    group_of: impl Fn(&str) -> RunGroup,
    slot: usize,
    moved_group: RunGroup,
) -> RunDrop {
    let count = |group| {
        others
            .iter()
            .filter(|card| group_of(card.id()) == group)
            .count()
    };
    let holding = count(RunGroup::Holding);
    let line_end = holding + count(RunGroup::InLine);
    let (first, last) = match moved_group {
        RunGroup::Holding => (0, holding),
        RunGroup::InLine => (holding, line_end),
        RunGroup::Parked => (line_end, others.len()),
    };
    let slot = slot.clamp(first, last);
    let id_at = |index: usize| others.get(index).map(|card| card.id().to_owned());
    let anchor = if slot < last {
        id_at(slot).map(|task_id| RunOrderAnchor::Before { task_id })
    } else if moved_group == RunGroup::Holding && holding > 0 {
        id_at(holding - 1).map(|task_id| RunOrderAnchor::After { task_id })
    } else {
        None
    };
    RunDrop {
        slot,
        anchor: anchor.unwrap_or(RunOrderAnchor::End),
    }
}

/// The stored position an anchor stands for. `moved_from` is where the moved card was in this column.
#[must_use]
pub fn anchor_to_raw_position<Card: RunOrderTask>(
    others: &[Card],
    anchor: &RunOrderAnchor,
    moved_from: Option<Number>,
) -> Option<Number> {
    let task_id = anchor.task_id()?;
    let mut position = others
        .iter()
        .find(|card| card.id() == task_id)?
        .position()
        .get();
    if moved_from.is_some_and(|from| position > from.get()) {
        position -= 1.0;
    }
    if matches!(anchor, RunOrderAnchor::After { .. }) {
        position += 1.0;
    }
    Some(Number::new(position))
}

/// The ids with the task at the anchor, or last when the anchor's card is not there.
#[must_use]
pub fn ids_with_task_at_anchor(
    ids: &[String],
    task_id: &str,
    anchor: &RunOrderAnchor,
) -> Vec<String> {
    let mut placed: Vec<String> = ids.iter().filter(|id| *id != task_id).cloned().collect();
    let named = anchor
        .task_id()
        .and_then(|named| placed.iter().position(|id| id == named));
    let index = match named {
        Some(index) if matches!(anchor, RunOrderAnchor::After { .. }) => index + 1,
        Some(index) => index,
        None => placed.len(),
    };
    placed.insert(index, task_id.to_owned());
    placed
}
