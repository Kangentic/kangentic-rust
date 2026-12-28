//! Which windows of the Command Terminal match a terminal that runs.

use indexmap::{IndexMap, IndexSet};
use kangentic_shared_domain::command_terminal::command_terminal_slot_number;
use kangentic_shared_domain::sessions::is_command_terminal_session;
use kangentic_shared_domain::sessions::{SessionRow, is_live_session_status};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::sessions::TransientSessionEntry;
use serde::{Deserialize, Serialize};

/// A window, and the slot it is for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandWindowSlotRef {
    pub window_id: String,
    pub slot: String,
}

/// What has to happen so that each running terminal has a window, and no window stands without one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandWindowReconcilePlan {
    pub close_window_ids: Vec<String>,
    /// From the lowest number up.
    pub open_slots: Vec<String>,
}

/// A slot with a name of another kind comes last.
fn slot_number(slot: &str) -> f64 {
    command_terminal_slot_number(Some(slot)).map_or(f64::INFINITY, |number| number.get())
}

/// The slots of a project that a running or a queued session holds. The pairing of slots and sessions can miss
/// one, so the sessions count as well.
fn live_slots<Row: SessionRow>(
    transient_sessions: &IndexMap<String, Shared<TransientSessionEntry>>,
    sessions: &[Row],
    project_id: &str,
) -> IndexSet<String> {
    let live = || {
        sessions
            .iter()
            .filter(|session| is_live_session_status(session.status()))
    };
    let live_ids: IndexSet<&str> = live().map(SessionRow::id).collect();
    let paired = transient_sessions
        .values()
        .filter(|entry| {
            entry.project_id == project_id && live_ids.contains(entry.session_id.as_str())
        })
        .map(|entry| entry.slot.clone());
    let unpaired = live()
        .filter(|session| {
            is_command_terminal_session(*session) && session.project_id() == project_id
        })
        .filter_map(|session| session.command_terminal_slot())
        .filter(|slot| !slot.is_empty())
        .map(str::to_owned);
    paired.chain(unpaired).collect()
}

#[must_use]
pub fn plan_command_window_reconciliation<Row: SessionRow>(
    windows: &[CommandWindowSlotRef],
    transient_sessions: &IndexMap<String, Shared<TransientSessionEntry>>,
    sessions: &[Row],
    project_id: &str,
    max_windows: usize,
) -> CommandWindowReconcilePlan {
    let live_slots = live_slots(transient_sessions, sessions, project_id);
    let close_window_ids: Vec<String> = windows
        .iter()
        .filter(|window| !live_slots.contains(&window.slot))
        .map(|window| window.window_id.clone())
        .collect();
    let mut open_slots: Vec<String> = live_slots
        .into_iter()
        .filter(|slot| !windows.iter().any(|window| window.slot == *slot))
        .collect();
    open_slots.sort_by(|first, second| slot_number(first).total_cmp(&slot_number(second)));
    let kept_count = windows.len() - close_window_ids.len();
    open_slots.truncate(max_windows.saturating_sub(kept_count));
    CommandWindowReconcilePlan {
        close_window_ids,
        open_slots,
    }
}
