//! Compares many recorded cases in one go.

use std::panic::catch_unwind;

use kangentic_port_fixtures::{Case, load};
use serde_json::Value;

/// The cases of `fixtures/<recording>.json`.
pub(crate) fn cases(recording: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), recording)
}

/// Compares each case with the answer beside it. A case that differs prints where, and the ones after it are
/// compared all the same, so one run shows every difference.
pub(crate) fn assert_all_return(answered: &[(Case, Value)]) {
    let differing = answered
        .iter()
        .filter(|(case, answer)| catch_unwind(|| case.assert_returns(answer)).is_err())
        .count();
    assert_eq!(
        differing,
        0,
        "of {} cases. Each is named above",
        answered.len()
    );
}
