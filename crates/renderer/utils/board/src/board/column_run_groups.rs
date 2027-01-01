//! Which cards of a column with an agent limit hold a slot, which wait in line and which are parked.

use indexmap::IndexMap;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{Number, OrUnknown, Session, SessionStatus, SuspendedBy};
use serde::{Deserialize, Serialize};

use crate::board::task_progress::{SessionDisplayKind, TaskProgressInputs, get_task_progress};

fn group_of_kind(kind: SessionDisplayKind) -> RunGroup {
    use SessionDisplayKind as Kind;
    match kind {
        Kind::Running | Kind::Initializing => RunGroup::Holding,
        Kind::Queued | Kind::Preparing => RunGroup::InLine,
        Kind::Suspended | Kind::Exited | Kind::None => RunGroup::Parked,
    }
}

/// What a card's session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardRunState {
    pub kind: SessionDisplayKind,
    pub paused_by_user: bool,
}

#[must_use]
pub fn card_run_state(
    session: Option<&Session>,
    spawn_progress_label: Option<&str>,
) -> CardRunState {
    let progress = get_task_progress(TaskProgressInputs {
        session,
        spawn_progress_label,
        ..TaskProgressInputs::default()
    });
    CardRunState {
        kind: (&progress).into(),
        paused_by_user: session.is_some_and(|session| {
            session.status == SessionStatus::Suspended
                && session.suspended_by == Some(Some(OrUnknown::Known(SuspendedBy::User)))
        }),
    }
}

/// The run states of some cards. Two are equal when nothing changed for any of them, which is when the board
/// need not draw again.
///
/// The original joins them into one text to compare, `cardRunStatesKey`, and reads that text back.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardRunStates(IndexMap<String, CardRunState>);

impl CardRunStates {
    /// Reads the sessions, and what the main process says it is doing before an agent starts, both by task.
    #[must_use]
    pub fn new(
        task_ids: &[String],
        session_by_task_id: &IndexMap<String, Session>,
        spawn_progress: &IndexMap<String, String>,
    ) -> Self {
        let state = |task_id: &String| {
            let label = spawn_progress.get(task_id).map(String::as_str);
            let state = card_run_state(session_by_task_id.get(task_id), label);
            (task_id.clone(), state)
        };
        Self(task_ids.iter().map(state).collect())
    }

    /// The state of one card. One that was not asked for has no session.
    #[must_use]
    pub fn of(&self, task_id: &str) -> CardRunState {
        self.0.get(task_id).copied().unwrap_or(CardRunState {
            kind: SessionDisplayKind::None,
            paused_by_user: false,
        })
    }
}

/// The group a card joins when it comes into a column.
#[must_use]
pub fn arriving_run_group(auto_spawn: bool, paused_by_user: bool) -> RunGroup {
    if auto_spawn && !paused_by_user {
        RunGroup::InLine
    } else {
        RunGroup::Parked
    }
}

/// A card in a column with an agent limit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunCard {
    pub id: String,
    pub position: Number,
    pub state: CardRunState,
    /// Set while the card is on its way into the column.
    pub arriving_as: Option<RunGroup>,
}

/// A column with an agent limit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunColumn {
    pub id: String,
    pub max_agents: Number,
    pub cards: Vec<RunCard>,
}

/// The group of each card, by column.
pub type ColumnRunGroups = IndexMap<String, IndexMap<String, RunGroup>>;

/// Gives the group of each card in one column, or `None` for a column with no limit. A card it does not know is
/// parked.
#[must_use]
pub fn run_group_of_column<'a>(
    groups: &'a ColumnRunGroups,
    column_id: &str,
) -> Option<impl Fn(&str) -> RunGroup + use<'a>> {
    let column = groups.get(column_id)?;
    Some(move |task_id: &str| column.get(task_id).copied().unwrap_or(RunGroup::Parked))
}

fn groups_of_column(
    column: &RunColumn,
    before: Option<&IndexMap<String, RunGroup>>,
) -> IndexMap<String, RunGroup> {
    let mut groups = IndexMap::new();
    let mut started_since = Vec::new();
    let mut slots_held = 0_u32;
    for card in &column.cards {
        if let Some(arriving_as) = card.arriving_as {
            groups.insert(card.id.clone(), arriving_as);
            continue;
        }
        let held_a_slot =
            before.and_then(|before| before.get(&card.id)) == Some(&RunGroup::Holding);
        // An agent that starts again keeps its slot.
        let group = if held_a_slot && card.state.kind == SessionDisplayKind::Preparing {
            RunGroup::Holding
        } else {
            group_of_kind(card.state.kind)
        };
        if group == RunGroup::Holding {
            if before.is_some() && !held_a_slot {
                started_since.push(card);
                continue;
            }
            slots_held += 1;
        }
        groups.insert(card.id.clone(), group);
    }
    // One that starts before the last has let go of its slot stays in line until it does.
    started_since.sort_by(|left, right| left.position.get().total_cmp(&right.position.get()));
    for card in started_since {
        let has_room = f64::from(slots_held) < column.max_agents.get();
        let group = if has_room {
            RunGroup::Holding
        } else {
            RunGroup::InLine
        };
        groups.insert(card.id.clone(), group);
        slots_held += 1;
    }
    groups
}

/// The groups to draw now. `frozen` keeps each card in the group it was drawn in, as during a drag.
#[must_use]
pub fn next_column_run_groups(
    previous: &ColumnRunGroups,
    columns: &[RunColumn],
    frozen: bool,
) -> ColumnRunGroups {
    let next = |column: &RunColumn| {
        let before = previous.get(&column.id);
        let mut groups = groups_of_column(column, before);
        if let Some(before) = before.filter(|_| frozen) {
            for (task_id, group) in &mut groups {
                *group = before.get(task_id).copied().unwrap_or(*group);
            }
        }
        (column.id.clone(), groups)
    };
    columns.iter().map(next).collect()
}
