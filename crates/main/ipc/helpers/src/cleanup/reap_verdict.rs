//! `reap-verdict.ts`: which tasks still have a process in their worktree after a reap.

use std::collections::HashSet;

use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_shared_types::{LeftoverProcessOutcome, LeftoverProcessPlace};

/// `ReapVerdict`. The default is `NOTHING_LEFT_RUNNING`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReapVerdict {
    pub tasks_left_running_in_worktree: HashSet<String>,
}

/// `isLeftInWorktree`
#[must_use]
pub fn is_left_in_worktree(outcome: LeftoverProcessOutcome, place: LeftoverProcessPlace) -> bool {
    place == LeftoverProcessPlace::Worktree && outcome != LeftoverProcessOutcome::Stopped
}

/// `reapVerdictOf`
#[must_use]
pub fn reap_verdict_of(entries: &[LeftoverEntry]) -> ReapVerdict {
    let left = entries
        .iter()
        .filter(|entry| is_left_in_worktree(entry.outcome, entry.place));
    ReapVerdict {
        tasks_left_running_in_worktree: left.map(|entry| entry.task_id.clone()).collect(),
    }
}
