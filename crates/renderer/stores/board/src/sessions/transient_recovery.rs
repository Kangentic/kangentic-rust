//! Pairs the Command Terminals that still run with the slots of the panel, after a reload lost the pairs.

use std::cmp::Ordering;
use std::collections::HashSet;

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::compare_text;
use kangentic_shared_domain::sessions::{
    SessionRow, is_command_terminal_session, is_live_session_status,
};
use kangentic_shared_types::Session;

use super::state::TransientSessionEntry;
use super::transient::{build_transient_session_entry, transient_key};
use crate::Shared;

fn is_live_transient(session: &Shared<Session>) -> bool {
    is_command_terminal_session(session) && is_live_session_status(session.status)
}

fn by_started_at_then_id(first: &Shared<Session>, second: &Shared<Session>) -> Ordering {
    compare_text(&first.started_at, &second.started_at)
        .then_with(|| compare_text(&first.id, &second.id))
}

/// The first of `slot-1`, `slot-2` and so on that is free.
fn lowest_free_slot(claimed: &HashSet<String>) -> String {
    let mut number = 1;
    loop {
        let slot = format!("slot-{number}");
        if !claimed.contains(&slot) {
            return slot;
        }
        number += 1;
    }
}

/// A live Command Terminal of this project and slot that no entry has yet.
#[must_use]
pub fn find_adoptable_transient_session<'a>(
    sessions: &'a [Shared<Session>],
    transient_sessions: &IndexMap<String, Shared<TransientSessionEntry>>,
    project_id: &str,
    slot: &str,
) -> Option<&'a Shared<Session>> {
    sessions.iter().find(|session| {
        is_live_transient(session)
            && session.project_id == project_id
            && SessionRow::command_terminal_slot(*session) == Some(slot)
            && !transient_sessions
                .values()
                .any(|entry| entry.session_id == session.id)
    })
}

/// The entries with every live Command Terminal in one of them, or `None` when none is missing.
///
/// A session keeps its own slot when that is free. The others take the lowest free ones, oldest first.
#[must_use]
pub fn plan_transient_recovery(
    sessions: &[Shared<Session>],
    transient_sessions: &IndexMap<String, Shared<TransientSessionEntry>>,
) -> Option<IndexMap<String, Shared<TransientSessionEntry>>> {
    let live: Vec<&Shared<Session>> = sessions
        .iter()
        .filter(|session| is_live_transient(session))
        .collect();
    let projects: IndexSet<&str> = live
        .iter()
        .map(|session| session.project_id.as_str())
        .collect();
    let mut found: Vec<(String, String, &Shared<Session>)> = Vec::new();

    for project_id in projects {
        let of_project: Vec<&Shared<Session>> = live
            .iter()
            .copied()
            .filter(|session| session.project_id == project_id)
            .collect();
        let mut claimed_slots: HashSet<String> = HashSet::new();
        let mut paired: HashSet<&str> = HashSet::new();
        for entry in transient_sessions.values() {
            if entry.project_id == project_id
                && of_project
                    .iter()
                    .any(|session| session.id == entry.session_id)
            {
                claimed_slots.insert(entry.slot.clone());
                paired.insert(&entry.session_id);
            }
        }
        let mut unpaired: Vec<&Shared<Session>> = of_project
            .into_iter()
            .filter(|session| !paired.contains(session.id.as_str()))
            .collect();
        unpaired.sort_by(|first, second| by_started_at_then_id(first, second));

        let mut rehome = Vec::new();
        for session in unpaired {
            match SessionRow::command_terminal_slot(session).filter(|slot| !slot.is_empty()) {
                Some(slot) if !claimed_slots.contains(slot) => {
                    claimed_slots.insert(slot.to_owned());
                    found.push((project_id.to_owned(), slot.to_owned(), session));
                }
                _ => rehome.push(session),
            }
        }
        for session in rehome {
            let slot = lowest_free_slot(&claimed_slots);
            claimed_slots.insert(slot.clone());
            found.push((project_id.to_owned(), slot, session));
        }
    }

    if found.is_empty() {
        return None;
    }
    let mut next = transient_sessions.clone();
    for (project_id, slot, session) in found {
        next.insert(
            transient_key(&project_id, &slot),
            Shared::new(build_transient_session_entry(&project_id, &slot, session)),
        );
    }
    Some(next)
}
