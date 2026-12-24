//! `pr-readiness-note.ts`: the end of a sentence about a pull request.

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "pr-readiness-note") {
            let state: Option<OrUnknown<PRState>> = case.argument(0);
            let readiness: Option<OrUnknown<PRMergeReadiness>> = case.argument(1);
            case.assert_returns(&pr_readiness_note(state.as_ref(), readiness.as_ref()));
        }
    }
}
