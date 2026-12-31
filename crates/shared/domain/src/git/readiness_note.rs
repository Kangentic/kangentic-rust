//! The end of a sentence about a pull request.

use kangentic_shared_types::{OrUnknown, PRMergeReadiness, PRState};

/// `prReadinessNote(state, readiness)`: whether it can merge, unless it is merged or closed.
#[must_use]
pub fn pr_readiness_note(
    state: Option<&OrUnknown<PRState>>,
    readiness: Option<&OrUnknown<PRMergeReadiness>>,
) -> String {
    let is_over = state.is_some_and(|state| *state == PRState::Merged || *state == PRState::Closed);
    readiness
        .filter(|_| !is_over)
        .map(ToString::to_string)
        .filter(|readiness| !readiness.is_empty())
        .map(|readiness| format!(", merge {readiness}"))
        .unwrap_or_default()
}
